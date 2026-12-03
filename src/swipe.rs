// SPDX-License-Identifier: GPL-3.0-only

//! Sideways swipes reach the sideways lists inside the popup's scrolling.
//!
//! Once iced's scrollable has scrolled, it keeps every wheel and touchpad
//! event to itself for 1.5 s (a "transaction"), so a swipe along the hours
//! right after scrolling the page, or one that starts a little diagonally,
//! never reaches them. A button release ends the transaction: before a
//! mostly sideways scroll, this wrapper hands the page one, of a button no
//! one has, so the scroll then goes to what's under the pointer.
//!
//! The popup's content passes through here, so Space is made Enter here too.
//!
//! And the wheel over a card that takes it (the calendar's months, a
//! slider, the weather's places) goes to the page instead while the page
//! has more than fits: scrolling down the popup turned months and volumes
//! on the way. See [`wheel`].

use std::cell::Cell;

use cosmic::iced::{
    Event, Length, Rectangle, Size, Vector, keyboard,
    advanced::{
        Clipboard, Layout, Shell, layout, mouse, overlay, renderer,
        widget::{Operation, Tree, Widget, tree},
    },
};

pub struct Swipe<'a, Message, Theme, Renderer>(cosmic::iced::Element<'a, Message, Theme, Renderer>);

pub fn swipe<'a, Message, Theme, Renderer>(
    content: impl Into<cosmic::iced::Element<'a, Message, Theme, Renderer>>,
) -> Swipe<'a, Message, Theme, Renderer> {
    Swipe(content.into())
}

thread_local! {
    /// The popup's page has more than fits: the wheel scrolls it.
    static PAGE_SCROLLS: Cell<bool> = const { Cell::new(false) };
    /// Shift is held: the wheel is for the card under it all the same.
    static SHIFT: Cell<bool> = const { Cell::new(false) };
}

/// Whether a turn of the wheel is the card's under the pointer, or left to
/// the page. Sideways is always the card's: the page only goes up and down.
fn card_takes(sideways: bool, page_scrolls: bool, shift: bool) -> bool {
    sideways || shift || !page_scrolls
}

/// A card (or a slider) the wheel does something on, while the page under
/// it doesn't scroll: iced's `mouse_area` takes every turn, so a popup
/// taller than the screen stopped scrolling wherever one of these was.
pub struct Wheel<'a, Message, Theme, Renderer> {
    content: cosmic::iced::Element<'a, Message, Theme, Renderer>,
    on_scroll: Box<dyn Fn(mouse::ScrollDelta) -> Message + 'a>,
}

pub fn wheel<'a, Message, Theme, Renderer>(
    content: impl Into<cosmic::iced::Element<'a, Message, Theme, Renderer>>,
    on_scroll: impl Fn(mouse::ScrollDelta) -> Message + 'a,
) -> Wheel<'a, Message, Theme, Renderer> {
    Wheel { content: content.into(), on_scroll: Box::new(on_scroll) }
}

impl<Message, Theme, Renderer: renderer::Renderer> Widget<Message, Theme, Renderer> for Wheel<'_, Message, Theme, Renderer> {
    crate::frost::passthrough!(content);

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
        // What's inside first: the hours scroll sideways within the weather.
        self.content.as_widget_mut().update(tree, event, layout, cursor, renderer, clipboard, shell, viewport);
        if let Event::Mouse(mouse::Event::WheelScrolled { delta }) = event
            && !shell.is_event_captured()
            && cursor.is_over(layout.bounds())
            && card_takes(sideways(event), PAGE_SCROLLS.get(), SHIFT.get())
        {
            shell.publish((self.on_scroll)(*delta));
            shell.capture_event();
        }
    }
}

crate::frost::element!(Wheel);

/// More sideways than up or down.
fn sideways(event: &Event) -> bool {
    match event {
        Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
            let (x, y) = match *delta {
                mouse::ScrollDelta::Lines { x, y } | mouse::ScrollDelta::Pixels { x, y } => (x, y),
            };
            x.abs() > y.abs()
        }
        _ => false,
    }
}

// Transparent: the content's own tree node, layout and drawing.
impl<Message, Theme, Renderer: renderer::Renderer> Widget<Message, Theme, Renderer> for Swipe<'_, Message, Theme, Renderer> {
    fn size(&self) -> Size<Length> {
        self.0.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.0.as_widget().size_hint()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        self.0.as_widget_mut().layout(tree, renderer, limits)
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
        self.0.as_widget().draw(tree, renderer, theme, style, layout, cursor, viewport);
    }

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

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn Operation) {
        self.0.as_widget_mut().operate(tree, layout, renderer, operation);
    }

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
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => SHIFT.set(modifiers.shift()),
            // This is the scrolling's own layout: its content is its child.
            Event::Mouse(mouse::Event::WheelScrolled { .. }) => {
                PAGE_SCROLLS.set(layout.children().next().is_some_and(|page| page.bounds().height > layout.bounds().height + 0.5));
            }
            _ => {}
        }
        if sideways(event) {
            // Not a button anything listens to; it only ends the transaction.
            let release = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Other(u16::MAX)));
            self.0.as_widget_mut().update(tree, &release, layout, cursor, renderer, clipboard, shell, viewport);
        }
        self.0.as_widget_mut().update(tree, event, layout, cursor, renderer, clipboard, shell, viewport);
        // Space presses the focused button, as Enter does: libcosmic's
        // buttons know only Enter. Not when a text field typed it.
        if let Event::Keyboard(keyboard::Event::KeyPressed { key: keyboard::Key::Character(c), modifiers, location, repeat, .. }) = event
            && c == " "
            && !shell.is_event_captured()
        {
            let enter = keyboard::Key::Named(keyboard::key::Named::Enter);
            let enter = Event::Keyboard(keyboard::Event::KeyPressed {
                key: enter.clone(),
                modified_key: enter,
                physical_key: keyboard::key::Physical::Code(keyboard::key::Code::Enter),
                location: *location,
                modifiers: *modifiers,
                text: None,
                repeat: *repeat,
            });
            self.0.as_widget_mut().update(tree, &enter, layout, cursor, renderer, clipboard, shell, viewport);
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.0.as_widget().mouse_interaction(tree, layout, cursor, viewport, renderer)
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        self.0.as_widget_mut().overlay(tree, layout, renderer, viewport, translation)
    }

    fn drag_destinations(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        dnd_rectangles: &mut cosmic::iced::advanced::clipboard::DndDestinationRectangles,
    ) {
        self.0.as_widget().drag_destinations(tree, layout, renderer, dnd_rectangles);
    }
}

impl<'a, Message: 'a, Theme: 'a, Renderer: renderer::Renderer + 'a> From<Swipe<'a, Message, Theme, Renderer>>
    for cosmic::iced::Element<'a, Message, Theme, Renderer>
{
    fn from(swipe: Swipe<'a, Message, Theme, Renderer>) -> Self {
        Self::new(swipe)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_sideways_scrolls() {
        let wheel = |x, y| Event::Mouse(mouse::Event::WheelScrolled { delta: mouse::ScrollDelta::Pixels { x, y } });
        assert!(sideways(&wheel(-12.0, 3.0)));
        assert!(!sideways(&wheel(2.0, -9.0)));
        assert!(!sideways(&Event::Mouse(mouse::Event::CursorLeft)));
    }

    #[test]
    fn the_page_takes_the_wheel_while_it_scrolls() {
        // (sideways, page scrolls, shift)
        assert!(card_takes(false, false, false), "a popup that fits: the card's, as ever");
        assert!(!card_takes(false, true, false), "a long popup: the page's");
        assert!(card_takes(true, true, false), "a swipe along a card");
        assert!(card_takes(false, true, true), "Shift held");
    }
}

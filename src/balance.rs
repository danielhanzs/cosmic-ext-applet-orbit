// SPDX-License-Identifier: GPL-3.0-only

//! Something in the middle, what's before and after it on either side, the
//! shorter side padded to the longer: the middle stays at the centre (the
//! panel's clock, with the applet in the middle of the screen).

use cosmic::iced::{
    Event, Length, Point, Rectangle, Size, Vector,
    advanced::{
        Clipboard, Layout, Shell, layout, mouse, overlay, renderer,
        widget::{Operation, Tree, Widget},
    },
};

type Element<'a, Message, Theme, Renderer> = cosmic::iced::Element<'a, Message, Theme, Renderer>;

pub struct Balanced<'a, Message, Theme, Renderer> {
    /// Before, the middle, after.
    children: [Element<'a, Message, Theme, Renderer>; 3],
    spacing: f32,
    /// Along a row; else down a column.
    horizontal: bool,
}

pub fn balanced<'a, Message, Theme, Renderer>(
    before: impl Into<Element<'a, Message, Theme, Renderer>>,
    middle: impl Into<Element<'a, Message, Theme, Renderer>>,
    after: impl Into<Element<'a, Message, Theme, Renderer>>,
    spacing: f32,
    horizontal: bool,
) -> Balanced<'a, Message, Theme, Renderer> {
    Balanced { children: [before.into(), middle.into(), after.into()], spacing, horizontal }
}

/// Where the three go, from their sizes: the sides as long as the longer
/// of them, the one before ending at the middle, the one after starting at
/// it; all centred across. Their places, and the whole size.
fn arrange(sizes: [Size; 3], spacing: f32, horizontal: bool) -> ([Point; 3], Size) {
    let along = sizes.map(|s| if horizontal { s.width } else { s.height });
    let across = sizes.map(|s| if horizontal { s.height } else { s.width });
    let side = along[0].max(along[2]);
    let thick = across.iter().copied().fold(0.0, f32::max);
    let starts = [side - along[0], side + spacing, side + spacing + along[1] + spacing];
    let places = std::array::from_fn(|i| {
        let off = (thick - across[i]) / 2.0;
        if horizontal { Point::new(starts[i], off) } else { Point::new(off, starts[i]) }
    });
    let length = 2.0 * side + along[1] + 2.0 * spacing;
    (places, if horizontal { Size::new(length, thick) } else { Size::new(thick, length) })
}

impl<Message, Theme, Renderer: renderer::Renderer> Widget<Message, Theme, Renderer> for Balanced<'_, Message, Theme, Renderer> {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Shrink, Length::Shrink)
    }

    fn children(&self) -> Vec<Tree> {
        self.children.iter().map(Tree::new).collect()
    }

    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(&mut self.children);
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        let limits = limits.loose();
        let mut nodes: Vec<layout::Node> =
            self.children.iter_mut().zip(&mut tree.children).map(|(c, t)| c.as_widget_mut().layout(t, renderer, &limits)).collect();
        let (places, size) = arrange(std::array::from_fn(|i| nodes[i].size()), self.spacing, self.horizontal);
        for (node, at) in nodes.iter_mut().zip(places) {
            node.move_to_mut(at);
        }
        layout::Node::with_children(size, nodes)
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
        for ((child, tree), layout) in self.children.iter().zip(&tree.children).zip(layout.children()) {
            child.as_widget().draw(tree, renderer, theme, style, layout, cursor, viewport);
        }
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
        for ((child, tree), layout) in self.children.iter_mut().zip(&mut tree.children).zip(layout.children()) {
            child.as_widget_mut().update(tree, event, layout, cursor, renderer, clipboard, shell, viewport);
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
        self.children
            .iter()
            .zip(&tree.children)
            .zip(layout.children())
            .map(|((child, tree), layout)| child.as_widget().mouse_interaction(tree, layout, cursor, viewport, renderer))
            .max()
            .unwrap_or_default()
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn Operation) {
        for ((child, tree), layout) in self.children.iter_mut().zip(&mut tree.children).zip(layout.children()) {
            child.as_widget_mut().operate(tree, layout, renderer, operation);
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        overlay::from_children(&mut self.children, tree, layout, renderer, viewport, translation)
    }
}

crate::frost::element!(Balanced);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_middle_stays_at_the_centre() {
        // A wide side before, a narrow one after: the after side is padded.
        let (at, size) = arrange([Size::new(60.0, 20.0), Size::new(40.0, 24.0), Size::new(10.0, 16.0)], 4.0, true);
        assert_eq!(size, Size::new(168.0, 24.0));
        assert_eq!(at, [Point::new(0.0, 2.0), Point::new(64.0, 0.0), Point::new(108.0, 4.0)]);
        assert_eq!(at[1].x + 20.0, size.width / 2.0);
        // Down a column, nothing before: that side is padded instead.
        let (at, size) = arrange([Size::ZERO, Size::new(30.0, 40.0), Size::new(20.0, 50.0)], 0.0, false);
        assert_eq!(size, Size::new(30.0, 140.0));
        assert_eq!(at, [Point::new(15.0, 50.0), Point::new(0.0, 50.0), Point::new(5.0, 90.0)]);
    }
}

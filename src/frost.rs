// SPDX-License-Identifier: GPL-3.0-only

//! Frosted glass only behind what the popup draws.
//!
//! With the theme's frosted applets on, libcosmic asks the compositor to blur
//! the whole popup surface. With islands, the gaps between them are
//! transparent, so that blur shows there as a frosted sheet behind them.
//! Instead, Orbit turns libcosmic's blur off for the popup and asks for a
//! blur region of its own: the shapes of its surfaces, each rounded at the
//! corners in steps of whole pixels (a region is only rectangles).
//!
//! Where those surfaces are is only known once laid out, and scrolling and
//! the opening animation move them where drawn. So:
//!
//! - [`collect`] wraps the popup's content. On every frame drawn it gathers
//!   what the [`pane`]s inside report and, when that changed, delivers it
//!   outside `RedrawRequested`: via [`subscription`] when still, or through
//!   [`take_moved`] on the next frame's tick while things move (see [`Collect`]
//!   for why).
//! - [`scrolled`] wraps a scrollable. Inside it, widgets are laid out where
//!   they'd be unscrolled and told the visible part of the content as their
//!   viewport, so the offset is that viewport's corner less the scrollable's.
//! - [`moved`] is for widgets that draw their content somewhere else than
//!   laid out (see `shift`).
//! - [`pane`] wraps one surface and reports where it's drawn.
//! - [`anchor`] wraps something a popup opens from (the panel button, the
//!   header's menus) and keeps where it's drawn, for [`anchored`].
//! - [`measured`] wraps the whole of a popup of the popup's own (a header
//!   menu) and says its size, for its blur: a surface of its own, frosted
//!   over the popup under it, which the compositor can blur where an
//!   overlay drawn in the popup can't be.
//!
//! The passing between them goes through a thread local, set for the length
//! of one `update` call down the tree: nothing outlives the call.

use std::cell::RefCell;
use std::sync::{Mutex, OnceLock};

use cosmic::iced::{
    Event, Length, Rectangle, Size, Subscription, Vector,
    advanced::{
        Clipboard, Layout, Shell, layout, mouse, overlay, renderer,
        widget::{Operation, Tree, Widget, tree},
    },
    window,
};

/// A blur update gathered while drawing, delivered on the next event-loop turn
/// via [`subscription`] instead of synchronously inside `RedrawRequested`.
///
/// Publishing a message during `RedrawRequested` makes `iced_winit` run
/// `build_user_interfaces()` → `window.state.synchronize()`, which can update
/// a popup's viewport to a newly arrived Wayland configure/scale without
/// calling `configure_surface()`, panicking in `tiny-skia` (`Create pixel map`).
#[derive(Debug, Clone, PartialEq)]
pub enum Update {
    Panes(u64, Vec<Pane>),
    Measured(window::Id, Size),
}

#[derive(Default)]
struct Pending {
    panes: Option<(u64, Vec<Pane>)>,
    measured: Option<(window::Id, Size)>,
}

struct Bus {
    pending: Mutex<Pending>,
    notify: tokio::sync::Notify,
}

static BUS: OnceLock<Bus> = OnceLock::new();

fn bus() -> &'static Bus {
    BUS.get_or_init(|| Bus { pending: Mutex::new(Pending::default()), notify: tokio::sync::Notify::new() })
}

fn queue_panes(epoch: u64, panes: Vec<Pane>) {
    let b = bus();
    {
        let mut p = b.pending.lock().unwrap_or_else(|e| e.into_inner());
        p.panes = Some((epoch, panes));
    }
    b.notify.notify_one();
}

fn queue_measured(id: window::Id, size: Size) {
    let b = bus();
    {
        let mut p = b.pending.lock().unwrap_or_else(|e| e.into_inner());
        p.measured = Some((id, size));
    }
    b.notify.notify_one();
}

fn take_pending() -> (Option<(u64, Vec<Pane>)>, Option<(window::Id, Size)>) {
    let mut p = bus().pending.lock().unwrap_or_else(|e| e.into_inner());
    (p.panes.take(), p.measured.take())
}

/// Streams blur updates queued by [`Collect`] and [`Measured`] outside
/// `RedrawRequested`.
pub fn subscription() -> Subscription<Update> {
    use cosmic::iced::stream;
    use futures::SinkExt;
    Subscription::run_with("frost-blur", |_| {
        stream::channel(4, async |mut out| {
            let b = bus();
            loop {
                let (panes, measured) = take_pending();
                let had = panes.is_some() || measured.is_some();
                if let Some((epoch, panes)) = panes
                    && out.send(Update::Panes(epoch, panes)).await.is_err()
                {
                    break;
                }
                if let Some((id, size)) = measured
                    && out.send(Update::Measured(id, size)).await.is_err()
                {
                    break;
                }
                if !had {
                    b.notify.notified().await;
                }
            }
        })
    })
}

/// A surface where drawn on the popup, and the part of the popup it can show
/// in (the scrolling's bounds, or the popup's).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pane {
    pub bounds: Rectangle,
    pub clip: Rectangle,
}

/// One frame's gathering, while [`collect`] passes it down.
#[derive(Default)]
struct Gathering {
    panes: Vec<Pane>,
    /// The scrollables' bounds, innermost last.
    frames: Vec<Rectangle>,
    /// How far content is moved where drawn, added up.
    moved: Vector,
}

/// The blur last asked for and one gathered since, waiting for the next
/// frame's tick, each with the epoch it's for.
#[derive(Default)]
struct Blur {
    asked: Option<(u64, Vec<Pane>)>,
    moved: Option<(u64, Vec<Pane>)>,
}

thread_local! {
    static GATHERING: RefCell<Option<Gathering>> = const { RefCell::new(None) };
    static BLUR: RefCell<Blur> = RefCell::new(Blur::default());
    /// Where each [`anchor`] was last drawn, by its name.
    static ANCHORS: RefCell<Vec<(&'static str, Rectangle)>> = const { RefCell::new(Vec::new()) };
    /// The size each [`measured`] surface last said, by its window.
    static MEASURED: RefCell<Vec<(window::Id, Size)>> = const { RefCell::new(Vec::new()) };
}

/// Where the panes moved to while frames ticked, if anywhere new since the
/// blur was last asked for in this `epoch`. Taking it counts as asking.
pub fn take_moved(epoch: u64) -> Option<Vec<Pane>> {
    BLUR.with_borrow_mut(|blur| {
        let (at, panes) = blur.moved.take().filter(|(at, _)| *at == epoch)?;
        blur.asked = Some((at, panes.clone()));
        Some(panes)
    })
}

impl Gathering {
    /// Where something laid out at `bounds` is drawn, and what of the popup
    /// it can show in.
    fn drawn(&self, bounds: Rectangle, viewport: &Rectangle) -> Pane {
        match self.frames.last() {
            // Inside scrolling: the viewport is the content's visible part,
            // the frame where that shows.
            Some(&frame) => {
                let scrolled = Vector::new(viewport.x - frame.x, viewport.y - frame.y);
                Pane { bounds: bounds - scrolled + self.moved, clip: frame }
            }
            None => Pane { bounds: bounds + self.moved, clip: *viewport },
        }
    }
}

/// With the gathering, if a frame is being gathered.
fn gathering(f: impl FnOnce(&mut Gathering)) {
    GATHERING.with_borrow_mut(|g| {
        if let Some(g) = g {
            f(g);
        }
    });
}

fn redraw(event: &Event) -> bool {
    matches!(event, Event::Window(window::Event::RedrawRequested(_)))
}

/// The region to blur: each pane's rounded shape, in whole-pixel rows near
/// the corners, cut to what of it shows.
pub fn region(panes: &[Pane], radius: f32) -> Vec<Rectangle> {
    panes.iter().flat_map(|pane| rounded(pane.bounds, radius).into_iter().filter_map(move |r| r.intersection(&pane.clip))).collect()
}

/// A rounded rectangle as rectangles of whole pixels, all inside it: rows
/// stepped in at the corners, and one for the straight middle.
fn rounded(bounds: Rectangle, radius: f32) -> Vec<Rectangle> {
    // Whole pixels, inward, so no frost shows past the edges.
    let (left, top) = (bounds.x.ceil(), bounds.y.ceil());
    let (right, bottom) = ((bounds.x + bounds.width).floor(), (bounds.y + bounds.height).floor());
    let (width, height) = (right - left, bottom - top);
    if width <= 0.0 || height <= 0.0 {
        return Vec::new();
    }
    let r = radius.max(0.0).min(width / 2.0).min(height / 2.0).floor();
    // How far in each row of the corner starts, measured where the curve is
    // narrowest in that row (its edge nearer the corner).
    let inset = |row: f32| {
        let dy = r - row;
        (r - (r * r - dy * dy).max(0.0).sqrt()).ceil()
    };
    let mut rects = Vec::new();
    let mut row = 0.0;
    while row < r {
        // Rows that start as far in go together.
        let i = inset(row);
        let mut end = row + 1.0;
        while end < r && inset(end) == i {
            end += 1.0;
        }
        let w = width - 2.0 * i;
        if w > 0.0 {
            let h = end - row;
            rects.push(Rectangle { x: left + i, y: top + row, width: w, height: h });
            rects.push(Rectangle { x: left + i, y: bottom - end, width: w, height: h });
        }
        row = end;
    }
    if height > 2.0 * r {
        rects.push(Rectangle { x: left, y: top + r, width, height: height - 2.0 * r });
    }
    rects
}

/// Content passed through as it is, with something done around its update.
/// The rest of what a widget does goes straight to the content.
macro_rules! passthrough {
    ($content:tt) => {
        fn size(&self) -> Size<Length> {
            self.$content.as_widget().size()
        }

        fn size_hint(&self) -> Size<Length> {
            self.$content.as_widget().size_hint()
        }

        fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
            self.$content.as_widget_mut().layout(tree, renderer, limits)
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
            self.$content.as_widget().draw(tree, renderer, theme, style, layout, cursor, viewport);
        }

        fn tag(&self) -> tree::Tag {
            self.$content.as_widget().tag()
        }

        fn state(&self) -> tree::State {
            self.$content.as_widget().state()
        }

        fn children(&self) -> Vec<Tree> {
            self.$content.as_widget().children()
        }

        fn diff(&mut self, tree: &mut Tree) {
            self.$content.as_widget_mut().diff(tree);
        }

        fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn Operation) {
            self.$content.as_widget_mut().operate(tree, layout, renderer, operation);
        }

        fn mouse_interaction(
            &self,
            tree: &Tree,
            layout: Layout<'_>,
            cursor: mouse::Cursor,
            viewport: &Rectangle,
            renderer: &Renderer,
        ) -> mouse::Interaction {
            self.$content.as_widget().mouse_interaction(tree, layout, cursor, viewport, renderer)
        }

        fn overlay<'b>(
            &'b mut self,
            tree: &'b mut Tree,
            layout: Layout<'b>,
            renderer: &Renderer,
            viewport: &Rectangle,
            translation: Vector,
        ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
            self.$content.as_widget_mut().overlay(tree, layout, renderer, viewport, translation)
        }

        fn drag_destinations(
            &self,
            tree: &Tree,
            layout: Layout<'_>,
            renderer: &Renderer,
            dnd_rectangles: &mut cosmic::iced::advanced::clipboard::DndDestinationRectangles,
        ) {
            self.$content.as_widget().drag_destinations(tree, layout, renderer, dnd_rectangles);
        }
    };
}

macro_rules! element {
    ($name:ident) => {
        impl<'a, Message: 'a, Theme: 'a, Renderer: renderer::Renderer + 'a> From<$name<'a, Message, Theme, Renderer>>
            for cosmic::iced::Element<'a, Message, Theme, Renderer>
        {
            fn from(widget: $name<'a, Message, Theme, Renderer>) -> Self {
                Self::new(widget)
            }
        }
    };
}

pub(crate) use {element, passthrough};

type Content<'a, Message, Theme, Renderer> = cosmic::iced::Element<'a, Message, Theme, Renderer>;

/// Gathers where the panes inside are drawn, every frame, and says when it
/// changed or `epoch` did (for when the blur has to be asked for again).
///
/// A message sent synchronously while drawing has iced update the app,
/// synchronize every window's size, lay the popup out again and redraw, all
/// within the one frame — without reconfiguring the `tiny-skia` surface if a
/// popup resized concurrently, which panics in `PixmapMut::from_bytes`
/// ("Create pixel map"). So while `live` (another `Message::Frame` sure to
/// come), the change waits for that tick ([`take_moved`]), and when still it
/// is queued for [`subscription`] on the next event-loop turn instead.
pub struct Collect<'a, Message, Theme, Renderer> {
    content: Content<'a, Message, Theme, Renderer>,
    epoch: u64,
    live: bool,
}

pub fn collect<'a, Message, Theme, Renderer>(
    content: impl Into<Content<'a, Message, Theme, Renderer>>,
    epoch: u64,
    live: bool,
) -> Collect<'a, Message, Theme, Renderer> {
    Collect { content: content.into(), epoch, live }
}

impl<Message, Theme, Renderer: renderer::Renderer> Widget<Message, Theme, Renderer> for Collect<'_, Message, Theme, Renderer> {
    // No state of its own (that's in BLUR), only the content's tree under it.
    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_mut(&mut self.content));
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        self.content.as_widget_mut().layout(&mut tree.children[0], renderer, limits)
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
        self.content.as_widget().draw(&tree.children[0], renderer, theme, style, layout, cursor, viewport);
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn Operation) {
        self.content.as_widget_mut().operate(&mut tree.children[0], layout, renderer, operation);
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
        if !redraw(event) {
            self.content.as_widget_mut().update(&mut tree.children[0], event, layout, cursor, renderer, clipboard, shell, viewport);
            return;
        }
        let outer = GATHERING.replace(Some(Gathering::default()));
        self.content.as_widget_mut().update(&mut tree.children[0], event, layout, cursor, renderer, clipboard, shell, viewport);
        let panes = GATHERING.replace(outer).map(|g| g.panes).unwrap_or_default();
        let gathered = (self.epoch, panes);
        let publish = BLUR.with_borrow_mut(|blur| {
            if blur.asked.as_ref() == Some(&gathered) {
                blur.moved = None;
                None
            } else if self.live {
                blur.moved = Some(gathered);
                None
            } else {
                blur.moved = None;
                blur.asked = Some(gathered.clone());
                Some(gathered)
            }
        });
        if let Some((epoch, panes)) = publish {
            queue_panes(epoch, panes);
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
        self.content.as_widget().mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(&mut tree.children[0], layout, renderer, viewport, translation)
    }

    fn drag_destinations(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        dnd_rectangles: &mut cosmic::iced::advanced::clipboard::DndDestinationRectangles,
    ) {
        self.content.as_widget().drag_destinations(&tree.children[0], layout, renderer, dnd_rectangles);
    }
}

element!(Collect);

/// A scrollable, so the panes inside know how far it has scrolled them.
pub struct Scrolled<'a, Message, Theme, Renderer>(Content<'a, Message, Theme, Renderer>);

pub fn scrolled<'a, Message, Theme, Renderer>(content: impl Into<Content<'a, Message, Theme, Renderer>>) -> Scrolled<'a, Message, Theme, Renderer> {
    Scrolled(content.into())
}

impl<Message, Theme, Renderer: renderer::Renderer> Widget<Message, Theme, Renderer> for Scrolled<'_, Message, Theme, Renderer> {
    passthrough!(0);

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
        let gather = redraw(event);
        if gather {
            gathering(|g| g.frames.push(layout.bounds() + g.moved));
        }
        self.0.as_widget_mut().update(tree, event, layout, cursor, renderer, clipboard, shell, viewport);
        if gather {
            gathering(|g| _ = g.frames.pop());
        }
    }
}

element!(Scrolled);

/// Content drawn `by` away from where it's laid out.
pub fn moved(by: Vector, update: impl FnOnce()) {
    gathering(|g| g.moved += by);
    update();
    gathering(|g| g.moved -= by);
}

/// One surface: says where it's drawn.
pub struct PaneWidget<'a, Message, Theme, Renderer>(Content<'a, Message, Theme, Renderer>);

pub fn pane<'a, Message, Theme, Renderer>(content: impl Into<Content<'a, Message, Theme, Renderer>>) -> PaneWidget<'a, Message, Theme, Renderer> {
    PaneWidget(content.into())
}

impl<Message, Theme, Renderer: renderer::Renderer> Widget<Message, Theme, Renderer> for PaneWidget<'_, Message, Theme, Renderer> {
    passthrough!(0);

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
        if redraw(event) {
            gathering(|g| {
                let pane = g.drawn(layout.bounds(), viewport);
                g.panes.push(pane);
            });
        }
        self.0.as_widget_mut().update(tree, event, layout, cursor, renderer, clipboard, shell, viewport);
    }
}

element!(PaneWidget);

/// Something a popup opens from: keeps where it's drawn, for [`anchored`].
/// Outside a [`collect`] (the panel button, a full screen popup), where
/// it's laid out.
pub struct Anchor<'a, Message, Theme, Renderer>(Content<'a, Message, Theme, Renderer>, &'static str);

pub fn anchor<'a, Message, Theme, Renderer>(
    content: impl Into<Content<'a, Message, Theme, Renderer>>,
    name: &'static str,
) -> Anchor<'a, Message, Theme, Renderer> {
    Anchor(content.into(), name)
}

/// Where the [`anchor`] of that name was last drawn.
pub fn anchored(name: &str) -> Option<Rectangle> {
    ANCHORS.with_borrow(|anchors| anchors.iter().find(|(n, _)| *n == name).map(|(_, r)| *r))
}

impl<Message, Theme, Renderer: renderer::Renderer> Widget<Message, Theme, Renderer> for Anchor<'_, Message, Theme, Renderer> {
    passthrough!(0);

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
        if redraw(event) {
            let mut bounds = layout.bounds();
            gathering(|g| bounds = g.drawn(bounds, viewport).bounds);
            let name = self.1;
            ANCHORS.with_borrow_mut(|anchors| {
                anchors.retain(|(n, _)| *n != name);
                anchors.push((name, bounds));
            });
        }
        self.0.as_widget_mut().update(tree, event, layout, cursor, renderer, clipboard, shell, viewport);
    }
}

element!(Anchor);

/// The whole of a popup's own surface: queues its size whenever it's drawn
/// at a new one, so its blur can be asked for via [`subscription`].
pub struct Measured<'a, Message, Theme, Renderer> {
    content: Content<'a, Message, Theme, Renderer>,
    id: window::Id,
}

pub fn measured<'a, Message, Theme, Renderer>(
    content: impl Into<Content<'a, Message, Theme, Renderer>>,
    id: window::Id,
) -> Measured<'a, Message, Theme, Renderer> {
    Measured { content: content.into(), id }
}

impl<Message, Theme, Renderer: renderer::Renderer> Widget<Message, Theme, Renderer> for Measured<'_, Message, Theme, Renderer> {
    passthrough!(content);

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
        if redraw(event) {
            let (id, size) = (self.id, layout.bounds().size());
            let changed = MEASURED.with_borrow_mut(|measured| {
                if measured.iter().any(|m| *m == (id, size)) {
                    return false;
                }
                // Only the newest: the windows before it are gone.
                *measured = vec![(id, size)];
                true
            });
            if changed {
                queue_measured(id, size);
            }
        }
        self.content.as_widget_mut().update(tree, event, layout, cursor, renderer, clipboard, shell, viewport);
    }
}

element!(Measured);

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, width: f32, height: f32) -> Rectangle {
        Rectangle { x, y, width, height }
    }

    #[test]
    fn square_corners_are_one_rectangle() {
        assert_eq!(rounded(rect(0.0, 0.0, 100.0, 50.0), 0.0), vec![rect(0.0, 0.0, 100.0, 50.0)]);
    }

    #[test]
    fn rounded_stays_inside_the_curve() {
        let r = 16.0;
        let rects = rounded(rect(10.0, 20.0, 200.0, 100.0), r);
        // The middle runs edge to edge, the corner rows step in.
        assert!(rects.contains(&rect(10.0, 36.0, 200.0, 68.0)));
        for q in &rects {
            // Every corner of every rectangle is inside the rounded shape.
            for (x, y) in [(q.x, q.y), (q.x + q.width, q.y), (q.x, q.y + q.height), (q.x + q.width, q.y + q.height)] {
                let cx = x.clamp(10.0 + r, 210.0 - r);
                let cy = y.clamp(20.0 + r, 120.0 - r);
                assert!(((x - cx).powi(2) + (y - cy).powi(2)).sqrt() <= r + 0.001, "{q:?} pokes out at ({x}, {y})");
            }
        }
        // And it's close to the whole shape: within a pixel per corner row.
        let area: f32 = rects.iter().map(|q| q.width * q.height).sum();
        let exact = 200.0 * 100.0 - (4.0 - std::f32::consts::PI) * r * r;
        assert!(exact - area < 4.0 * r * 2.0, "{area} of {exact}");
    }

    #[test]
    fn region_is_cut_to_what_shows() {
        let pane = Pane { bounds: rect(0.0, -50.0, 100.0, 100.0), clip: rect(0.0, 0.0, 100.0, 500.0) };
        for q in region(&[pane], 16.0) {
            assert!(q.y >= 0.0 && q.y + q.height <= 50.0, "{q:?}");
        }
    }

    #[test]
    fn fractional_bounds_go_inward() {
        assert_eq!(rounded(rect(0.4, 0.6, 10.2, 10.0), 0.0), vec![rect(1.0, 1.0, 9.0, 9.0)]);
    }

    /// No-op renderer for tests (iced's `impl Renderer for ()` is debug-only).
    struct TestRenderer;

    impl renderer::Renderer for TestRenderer {
        fn start_layer(&mut self, _bounds: Rectangle) {}
        fn end_layer(&mut self) {}
        fn start_transformation(&mut self, _transformation: cosmic::iced::Transformation) {}
        fn end_transformation(&mut self) {}
        fn fill_quad(&mut self, _quad: renderer::Quad, _background: impl Into<cosmic::iced::Background>) {}
        fn reset(&mut self, _new_bounds: Rectangle) {}
        fn allocate_image(
            &mut self,
            _handle: &cosmic::iced::advanced::image::Handle,
            _callback: impl FnOnce(Result<cosmic::iced::advanced::image::Allocation, cosmic::iced::advanced::image::Error>) + Send + 'static,
        ) {
        }
    }

    /// Minimal leaf widget for driving `Widget::update` in tests.
    struct BoxWidget(Size);

    impl<Message, Theme, Renderer: renderer::Renderer> Widget<Message, Theme, Renderer> for BoxWidget {
        fn size(&self) -> Size<Length> {
            Size::new(Length::Fixed(self.0.width), Length::Fixed(self.0.height))
        }

        fn layout(&mut self, _tree: &mut Tree, _renderer: &Renderer, _limits: &layout::Limits) -> layout::Node {
            layout::Node::new(self.0)
        }

        fn draw(
            &self,
            _tree: &Tree,
            _renderer: &mut Renderer,
            _theme: &Theme,
            _style: &renderer::Style,
            _layout: Layout<'_>,
            _cursor: mouse::Cursor,
            _viewport: &Rectangle,
        ) {
        }
    }

    static TEST_BUS_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn measured_does_not_publish_during_redraw() {
        let _guard = TEST_BUS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _ = take_pending();
        let id = window::Id::unique();
        let size = Size::new(220.0, 127.0);
        let child: Content<'_, (), (), TestRenderer> = Content::new(BoxWidget(size));
        let mut widget = measured(child, id);
        let mut tree = Tree::new(&widget as &dyn Widget<_, _, _>);
        let node = widget.layout(&mut tree, &TestRenderer, &layout::Limits::NONE);
        let mut messages = Vec::new();
        let mut shell = Shell::new(&mut messages);
        let mut clipboard = cosmic::iced::advanced::clipboard::Null;
        let event = Event::Window(window::Event::RedrawRequested(std::time::Instant::now()));
        let viewport = Rectangle::with_size(size);

        widget.update(&mut tree, &event, Layout::new(&node), mouse::Cursor::Unavailable, &TestRenderer, &mut clipboard, &mut shell, &viewport);

        // Publishing during RedrawRequested makes iced_winit call build_user_interfaces ->
        // window.state.synchronize() without reconfiguring the tiny-skia surface, panicking
        // in PixmapMut::from_bytes ("Create pixel map").
        assert!(messages.is_empty(), "Measured::update must not publish synchronously during RedrawRequested");
        assert_eq!(take_pending().1, Some((id, size)));
    }

    #[test]
    fn collect_does_not_publish_during_redraw_when_idle() {
        let _guard = TEST_BUS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _ = take_pending();
        let size = Size::new(360.0, 480.0);
        let child: Content<'_, (), (), TestRenderer> = pane(Content::new(BoxWidget(size))).into();
        let mut widget = collect(child, 999, false);
        let mut tree = Tree::new(&widget as &dyn Widget<_, _, _>);
        let node = widget.layout(&mut tree, &TestRenderer, &layout::Limits::NONE);
        let mut messages = Vec::new();
        let mut shell = Shell::new(&mut messages);
        let mut clipboard = cosmic::iced::advanced::clipboard::Null;
        let event = Event::Window(window::Event::RedrawRequested(std::time::Instant::now()));
        let viewport = Rectangle::with_size(size);

        widget.update(&mut tree, &event, Layout::new(&node), mouse::Cursor::Unavailable, &TestRenderer, &mut clipboard, &mut shell, &viewport);

        assert!(messages.is_empty(), "Collect::update must not publish synchronously during RedrawRequested");
        let (panes, _) = take_pending();
        assert_eq!(panes, Some((999, vec![Pane { bounds: viewport, clip: viewport }])));
    }
}

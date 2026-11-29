//! A wrapper that really cuts its content to its bounds (or to a given rectangle, drawing it slid sideways). iced's
//! `container(..).clip(true)` only narrows the viewport it hands down, which text respects but backgrounds (the search
//! box, the selected row) don't.
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Renderer as _};
use iced::advanced::widget::{Operation, Tree};
use iced::advanced::{Clipboard, Shell, Widget, mouse, overlay};
use iced::{Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector};

use super::Message;

pub fn cut<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    Element::new(Cut(content.into(), None, 0.0))
}

/// `content` drawn `dx` to the right of its place and cut to `to`; it takes the mouse where it will be once in place.
pub fn slide<'a>(content: impl Into<Element<'a, Message>>, to: Rectangle, dx: f32) -> Element<'a, Message> {
    Element::new(Cut(content.into(), Some(to), dx))
}

/// The content, what to cut it to (its own bounds when none), and how far right of its place to draw it.
struct Cut<'a>(Element<'a, Message>, Option<Rectangle>, f32);

impl Widget<Message, Theme, Renderer> for Cut<'_> {
    fn size(&self) -> Size<Length> {
        self.0.as_widget().size()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        self.0.as_widget_mut().layout(&mut tree.children[0], renderer, limits)
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.0)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.0));
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn Operation) {
        self.0.as_widget_mut().operate(&mut tree.children[0], layout, renderer, operation);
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
        self.0.as_widget_mut().update(&mut tree.children[0], event, layout, cursor, renderer, clipboard, shell, viewport);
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
        let Some(shown) = self.1.unwrap_or_else(|| layout.bounds()).intersection(viewport) else { return };
        // what shows, where the content has it
        let seen = Rectangle { x: shown.x - self.2, ..shown };
        renderer.with_layer(shown, |r| {
            r.with_translation(Vector::new(self.2, 0.0), |r| self.0.as_widget().draw(&tree.children[0], r, theme, style, layout, cursor, &seen))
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
        self.0.as_widget().mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
    }

    fn overlay<'a>(
        &'a mut self,
        tree: &'a mut Tree,
        layout: Layout<'a>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'a, Message, Theme, Renderer>> {
        self.0.as_widget_mut().overlay(&mut tree.children[0], layout, renderer, viewport, translation)
    }
}

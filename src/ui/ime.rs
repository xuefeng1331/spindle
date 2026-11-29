//! Text the input method hasn't finished yet (pinyin before a word is picked), drawn inside its field.
//!
//! iced draws that text in a box of the window's background colour made opaque. Spindle's window is clear
//! black, since its shadow margin must stay see-through, so the box came out black. A field wrapped here takes
//! the text from iced and draws it at the caret in the field's own ink, underlined.
use iced::advanced::input_method::{InputMethod, Preedit};
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::text::{self, Paragraph as _, Renderer as _};
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Renderer as _, Shell, Widget, mouse, overlay};
use iced::alignment::Vertical;
use iced::{Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector, window};

use super::Message;
use crate::palette::SCREEN_TEXT;

/// Takes the unfinished text, and the caret it starts at, out of what a field asks of the window. The input
/// method stays on, so its word list still opens at the caret.
pub fn take_preedit(ime: &mut InputMethod) -> Option<(Rectangle, Preedit)> {
    match ime {
        InputMethod::Enabled { cursor, preedit, .. } => preedit.take().filter(|p| !p.content.is_empty()).map(|p| (*cursor, p)),
        InputMethod::Disabled => None,
    }
}

/// A text field whose unfinished input-method text is drawn by Spindle instead of iced.
pub fn field<'a>(input: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    Element::new(Field(input.into()))
}

struct Field<'a>(Element<'a, Message>);

type Paragraph = <Renderer as text::Renderer>::Paragraph;

/// The unfinished text, laid out once per redraw: the renderer keeps only a weak hold on a paragraph, so it
/// lives here between `update` and `draw`.
#[derive(Default)]
struct Composing(Option<(Rectangle, Paragraph)>);

impl Widget<Message, Theme, Renderer> for Field<'_> {
    fn size(&self) -> Size<Length> {
        self.0.as_widget().size()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        self.0.as_widget_mut().layout(&mut tree.children[0], renderer, limits)
    }

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Composing>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Composing::default())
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
        let mut messages = Vec::new();
        let mut inner = Shell::new(&mut messages);
        self.0.as_widget_mut().update(&mut tree.children[0], event, layout, cursor, renderer, clipboard, &mut inner, viewport);
        // the field says what it wants of the input method on every redraw, and only then
        if let Event::Window(window::Event::RedrawRequested(_)) = event {
            let laid_out = take_preedit(inner.input_method_mut()).map(|(caret, preedit)| {
                let paragraph = Paragraph::with_text(text::Text {
                    content: preedit.content.as_str(),
                    bounds: Size::INFINITE,
                    size: preedit.text_size.unwrap_or_else(|| renderer.default_size()),
                    line_height: text::LineHeight::default(),
                    font: renderer.default_font(),
                    align_x: text::Alignment::Default,
                    align_y: Vertical::Top,
                    shaping: text::Shaping::Advanced,
                    wrapping: text::Wrapping::None,
                });
                (caret, paragraph)
            });
            *tree.state.downcast_mut::<Composing>() = Composing(laid_out);
        }
        shell.merge(inner, |m| m);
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
        self.0.as_widget().draw(&tree.children[0], renderer, theme, style, layout, cursor, viewport);
        let Composing(Some((caret, paragraph))) = tree.state.downcast_ref::<Composing>() else { return };
        // shortcut: drawn over whatever follows the caret; fine in these short fields, where you type at the end
        let size = paragraph.min_bounds();
        let at = Point::new(caret.x, caret.center_y() - size.height / 2.0);
        let clip = layout.bounds();
        renderer.with_layer(clip, |r| {
            r.fill_paragraph(paragraph, at, SCREEN_TEXT, clip);
            let underline = Rectangle::new(at + Vector::new(0.0, size.height - 1.0), Size::new(size.width, 1.0));
            r.fill_quad(Quad { bounds: underline, ..Quad::default() }, SCREEN_TEXT);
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

#[cfg(test)]
mod tests {
    use super::*;
    use iced::advanced::input_method::Purpose;
    use iced::{Point, Size};

    fn caret() -> Rectangle {
        Rectangle::new(Point::new(40.0, 10.0), Size::new(1.0, 14.0))
    }

    fn composing(content: &str) -> InputMethod {
        InputMethod::Enabled {
            cursor: caret(),
            purpose: Purpose::Normal,
            preedit: Some(Preedit { content: content.to_string(), selection: Some(4..4), text_size: None }),
        }
    }

    #[test]
    fn unfinished_text_is_taken_and_the_input_method_stays_on() {
        let mut ime = composing("wang");
        let (at, text) = take_preedit(&mut ime).expect("the field is composing");
        assert_eq!((at, text.content.as_str()), (caret(), "wang"));
        assert!(
            matches!(ime, InputMethod::Enabled { cursor, preedit: None, .. } if cursor == caret()),
            "iced gets no text to draw, but keeps the caret for the word list: {ime:?}"
        );
    }

    #[test]
    fn nothing_to_draw_when_not_composing() {
        assert_eq!(take_preedit(&mut composing("")), None, "a word was just picked");
        let mut off = InputMethod::Disabled;
        assert_eq!(take_preedit(&mut off), None);
        assert!(matches!(off, InputMethod::Disabled));
    }
}

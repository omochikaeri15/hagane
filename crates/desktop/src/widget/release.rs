use std::slice;

use iced::advanced::{layout, mouse, overlay, renderer, widget, Clipboard, Layout, Shell, Widget};
use iced::{touch, Element, Event, Length, Rectangle, Size, Theme, Vector};

pub(crate) fn released<'a, Message: Clone + 'a>(content: impl Into<Element<'a, Message>>, on_release: Message) -> Element<'a, Message> {
    Element::new(Released { content: content.into(), on_release })
}

struct Released<'a, Message> {
    content: Element<'a, Message>,
    on_release: Message,
}

fn lets_go(event: &Event) -> bool {
    matches!(
        event,
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) | Event::Touch(touch::Event::FingerLifted { .. } | touch::Event::FingerLost { .. })
    )
}

impl<Message: Clone> Widget<Message, Theme, iced::Renderer> for Released<'_, Message> {
    fn children(&self) -> Vec<widget::Tree> {
        vec![widget::Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut widget::Tree) {
        tree.diff_children(slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(&mut self, tree: &mut widget::Tree, renderer: &iced::Renderer, limits: &layout::Limits) -> layout::Node {
        self.content.as_widget_mut().layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(&mut self, tree: &mut widget::Tree, layout: Layout<'_>, renderer: &iced::Renderer, operation: &mut dyn widget::Operation) {
        self.content.as_widget_mut().operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut widget::Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        self.content.as_widget_mut().update(&mut tree.children[0], event, layout, cursor, renderer, clipboard, shell, viewport);

        if lets_go(event) {
            shell.publish(self.on_release.clone());
        }
    }

    fn mouse_interaction(
        &self,
        tree: &widget::Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
    }

    fn draw(
        &self,
        tree: &widget::Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content.as_widget().draw(&tree.children[0], renderer, theme, style, layout, cursor, viewport);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut widget::Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, iced::Renderer>> {
        self.content.as_widget_mut().overlay(&mut tree.children[0], layout, renderer, viewport, translation)
    }
}

#[cfg(test)]
mod tests {
    use iced::advanced::clipboard;
    use iced::advanced::renderer::Headless;
    use iced::widget::{button, Space};
    use iced::{Font, Pixels, Point};

    use super::*;

    const PRESS: Event = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    const RELEASE: Event = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));

    fn heard(cursor: mouse::Cursor, events: &[Event]) -> Vec<&'static str> {
        let renderer = smol::block_on(<iced::Renderer as Headless>::new(Font::DEFAULT, Pixels(16.0), Some("tiny-skia"))).unwrap();
        let room = Size::new(200.0, 100.0);
        let unit = button(Space::new().width(Length::Fixed(40.0)).height(Length::Fixed(20.0))).on_press("clicked");
        let mut page = released(unit, "released");
        let mut tree = widget::Tree::new(&page);
        let node = page.as_widget_mut().layout(&mut tree, &renderer, &layout::Limits::new(Size::ZERO, room));
        let mut messages = Vec::new();

        for event in events {
            let mut shell = Shell::new(&mut messages);

            page.as_widget_mut().update(&mut tree, event, Layout::new(&node), cursor, &renderer, &mut clipboard::Null, &mut shell, &Rectangle::with_size(room));
        }

        messages
    }

    #[test]
    fn a_press_and_release_handled_by_one_view_still_reports_the_release() {
        // A stalled frame hands both events to the view built before the press, which has
        // no drag layer yet. The release has to come out of that view anyway, after the click.
        let over = mouse::Cursor::Available(Point::new(5.0, 5.0));

        assert_eq!(heard(over, &[PRESS, RELEASE]), ["clicked", "released"]);
    }

    #[test]
    fn a_release_is_reported_wherever_the_cursor_is() {
        let moved = Event::Mouse(mouse::Event::CursorMoved { position: Point::new(500.0, 500.0) });

        assert_eq!(heard(mouse::Cursor::Unavailable, &[moved, RELEASE]), ["released"]);
    }
}

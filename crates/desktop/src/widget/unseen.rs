use std::slice;

use iced::advanced::{layout, mouse, overlay, renderer, widget, Clipboard, Layout, Shell, Widget};
use iced::{Element, Event, Length, Rectangle, Size, Theme, Vector};

const DISMISSAL: Event = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Stance {
    Live,
    Dormant,
    Hidden,
}

pub(crate) fn unseen<'a, Message: 'a>(content: Element<'a, Message>, stance: Stance) -> Element<'a, Message> {
    Element::new(Unseen { content, stance })
}

struct Unseen<'a, Message> {
    content: Element<'a, Message>,
    stance: Stance,
}

#[derive(Default)]
struct Dismissed(bool);

impl<Message> Widget<Message, Theme, iced::Renderer> for Unseen<'_, Message> {
    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<Dismissed>()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(Dismissed::default())
    }

    fn children(&self) -> Vec<widget::Tree> {
        vec![widget::Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut widget::Tree) {
        if self.stance == Stance::Live {
            tree.state.downcast_mut::<Dismissed>().0 = false;
        }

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
        let widget::Tree { state, children, .. } = tree;
        let child = &mut children[0];

        if self.stance == Stance::Live {
            self.content.as_widget_mut().update(child, event, layout, cursor, renderer, clipboard, shell, viewport);

            return;
        }

        let dismissed = state.downcast_mut::<Dismissed>();

        if !std::mem::replace(&mut dismissed.0, true) {
            let mut said = Vec::new();
            let mut aside = Shell::new(&mut said);

            self.content.as_widget_mut().update(child, &DISMISSAL, layout, mouse::Cursor::Unavailable, renderer, clipboard, &mut aside, viewport);

            if aside.is_layout_invalid() {
                shell.invalidate_layout();
            }

            if aside.are_widgets_invalid() {
                shell.invalidate_widgets();
            }

            shell.request_redraw();
            said.into_iter().for_each(|message| shell.publish(message));
        }

        if matches!(event, Event::Window(_)) {
            self.content.as_widget_mut().update(child, event, layout, mouse::Cursor::Unavailable, renderer, clipboard, shell, viewport);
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
        if self.stance != Stance::Live {
            return mouse::Interaction::None;
        }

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
        let cursor = match self.stance {
            Stance::Live => cursor,
            Stance::Dormant => mouse::Cursor::Unavailable,
            Stance::Hidden => return,
        };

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
        if self.stance != Stance::Live {
            return None;
        }

        self.content.as_widget_mut().overlay(&mut tree.children[0], layout, renderer, viewport, translation)
    }
}

#[cfg(test)]
mod tests {
    use iced::advanced::clipboard;
    use iced::advanced::renderer::Headless;
    use iced::widget::{button, pick_list, Space};
    use iced::{Font, Pixels, Point};

    use super::*;

    const RELEASE: Event = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    const IDLE: Event = Event::Window(iced::window::Event::Unfocused);
    const OVER: mouse::Cursor = mouse::Cursor::Available(Point::new(5.0, 5.0));

    type Page = fn() -> Element<'static, &'static str>;

    struct Bench {
        renderer: iced::Renderer,
        tree: Option<widget::Tree>,
        page: Page,
    }

    impl Bench {
        fn new(page: Page) -> Self {
            let renderer = smol::block_on(<iced::Renderer as Headless>::new(Font::DEFAULT, Pixels(16.0), Some("tiny-skia"))).unwrap();

            Self { renderer, tree: None, page }
        }

        // One view pass: what the page said, and whether it holds an overlay afterwards.
        fn pass(&mut self, stance: Stance, events: &[Event]) -> (Vec<&'static str>, bool) {
            let room = Size::new(200.0, 100.0);
            let mut page = unseen((self.page)(), stance);
            let tree = self.tree.get_or_insert_with(|| widget::Tree::new(&page));

            tree.diff(&page);

            let node = page.as_widget_mut().layout(tree, &self.renderer, &layout::Limits::new(Size::ZERO, room));
            let mut messages = Vec::new();

            for event in events {
                let mut shell = Shell::new(&mut messages);

                page.as_widget_mut().update(tree, event, Layout::new(&node), OVER, &self.renderer, &mut clipboard::Null, &mut shell, &Rectangle::with_size(room));
            }

            let open = page.as_widget_mut().overlay(tree, Layout::new(&node), &self.renderer, &Rectangle::with_size(room), Vector::ZERO).is_some();

            (messages, open)
        }
    }

    fn menu() -> Element<'static, &'static str> {
        pick_list(["Red", "Floating"], Some("Red"), |picked| picked).into()
    }

    fn unit() -> Element<'static, &'static str> {
        button(Space::new().width(Length::Fixed(40.0)).height(Length::Fixed(20.0))).on_press("clicked").into()
    }

    #[test]
    fn a_menu_left_open_is_withheld_at_once_and_closed_for_good() {
        let mut bench = Bench::new(menu);

        assert!(bench.pass(Stance::Live, &[DISMISSAL]).1, "the press opens the menu");

        // The battle takes the window before any event reaches the page again.
        assert!(!bench.pass(Stance::Hidden, &[]).1);

        bench.pass(Stance::Hidden, &[IDLE]);

        assert!(!bench.pass(Stance::Live, &[]).1, "the menu must not come back with the page");
    }

    #[test]
    fn a_dormant_page_opens_nothing_and_hears_no_click() {
        let mut menu = Bench::new(menu);

        menu.pass(Stance::Dormant, &[DISMISSAL, RELEASE]);

        assert!(!menu.pass(Stance::Live, &[]).1);

        let mut unit = Bench::new(unit);

        assert!(unit.pass(Stance::Dormant, &[DISMISSAL, RELEASE]).0.is_empty());
        assert_eq!(unit.pass(Stance::Live, &[DISMISSAL, RELEASE]).0, ["clicked"]);
    }
}

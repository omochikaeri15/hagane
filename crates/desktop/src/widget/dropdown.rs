use iced::advanced::{layout, mouse, overlay, renderer, widget, Clipboard, Layout, Renderer as _, Shell, Widget};
use iced::widget::Space;
use iced::{touch, Element, Event, Length, Point, Rectangle, Size, Theme, Vector};

const GAP: f32 = 4.0;

pub(crate) fn dropdown<'a, Message: 'a>(base: impl Into<Element<'a, Message>>, menu: Option<Element<'a, Message>>) -> Dropdown<'a, Message> {
    let open = menu.is_some();

    Dropdown { base: base.into(), menu: menu.unwrap_or_else(|| Space::new().into()), open, width: None }
}

pub(crate) struct Dropdown<'a, Message> {
    base: Element<'a, Message>,
    menu: Element<'a, Message>,
    open: bool,
    width: Option<f32>,
}

impl<Message> Dropdown<'_, Message> {
    pub(crate) fn menu_width(self, width: f32) -> Self {
        Self { width: Some(width), ..self }
    }
}

impl<'a, Message: 'a> From<Dropdown<'a, Message>> for Element<'a, Message> {
    fn from(dropdown: Dropdown<'a, Message>) -> Self {
        Element::new(dropdown)
    }
}

impl<Message> Widget<Message, Theme, iced::Renderer> for Dropdown<'_, Message> {
    fn children(&self) -> Vec<widget::Tree> {
        vec![widget::Tree::new(&self.base), widget::Tree::new(&self.menu)]
    }

    fn diff(&self, tree: &mut widget::Tree) {
        tree.diff_children(&[&self.base, &self.menu]);
    }

    fn size(&self) -> Size<Length> {
        self.base.as_widget().size()
    }

    fn layout(&mut self, tree: &mut widget::Tree, renderer: &iced::Renderer, limits: &layout::Limits) -> layout::Node {
        self.base.as_widget_mut().layout(&mut tree.children[0], renderer, limits)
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
        self.base.as_widget_mut().update(&mut tree.children[0], event, layout, cursor, renderer, clipboard, shell, viewport);
    }

    fn operate(&mut self, tree: &mut widget::Tree, layout: Layout<'_>, renderer: &iced::Renderer, operation: &mut dyn widget::Operation) {
        self.base.as_widget_mut().operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn mouse_interaction(
        &self,
        tree: &widget::Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.base.as_widget().mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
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
        self.base.as_widget().draw(&tree.children[0], renderer, theme, style, layout, cursor, viewport);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut widget::Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, iced::Renderer>> {
        let (base, rest) = tree.children.split_at_mut(1);
        let below = self.base.as_widget_mut().overlay(&mut base[0], layout, renderer, viewport, translation);

        if !self.open {
            return below;
        }

        let bounds = layout.bounds();
        let menu = overlay::Element::new(Box::new(Menu {
            content: &mut self.menu,
            tree: &mut rest[0],
            position: Point::new(bounds.x, bounds.y + bounds.height + GAP) + translation,
            width: self.width.unwrap_or(bounds.width),
        }));

        Some(match below {
            Some(below) => overlay::Group::with_children(vec![below, menu]).overlay(),
            None => menu,
        })
    }
}

struct Menu<'a, 'b, Message> {
    content: &'b mut Element<'a, Message>,
    tree: &'b mut widget::Tree,
    position: Point,
    width: f32,
}

impl<Message> overlay::Overlay<Message, Theme, iced::Renderer> for Menu<'_, '_, Message> {
    fn layout(&mut self, renderer: &iced::Renderer, bounds: Size) -> layout::Node {
        let room = Size::new(self.width, (bounds.height - self.position.y).max(0.0));
        let limits = layout::Limits::new(Size::ZERO, room);

        self.content.as_widget_mut().layout(self.tree, renderer, &limits).move_to(self.position)
    }

    fn draw(&self, renderer: &mut iced::Renderer, theme: &Theme, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor) {
        renderer.with_layer(layout.bounds(), |renderer| {
            self.content.as_widget().draw(self.tree, renderer, theme, style, layout, cursor, &layout.bounds());
        });
    }

    fn operate(&mut self, layout: Layout<'_>, renderer: &iced::Renderer, operation: &mut dyn widget::Operation) {
        self.content.as_widget_mut().operate(self.tree, layout, renderer, operation);
    }

    fn update(
        &mut self,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
    ) {
        self.content.as_widget_mut().update(self.tree, event, layout, cursor, renderer, clipboard, shell, &layout.bounds());

        let pressed = matches!(
            event,
            Event::Mouse(mouse::Event::ButtonPressed(_) | mouse::Event::WheelScrolled { .. }) | Event::Touch(touch::Event::FingerPressed { .. })
        );

        if pressed && cursor.is_over(layout.bounds()) {
            shell.capture_event();
        }
    }

    fn mouse_interaction(&self, layout: Layout<'_>, cursor: mouse::Cursor, renderer: &iced::Renderer) -> mouse::Interaction {
        let shown = self.content.as_widget().mouse_interaction(self.tree, layout, cursor, &layout.bounds(), renderer);

        if cursor.is_over(layout.bounds()) { shown.max(mouse::Interaction::Idle) } else { shown }
    }
}

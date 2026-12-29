use iced::advanced::{layout, mouse, overlay, renderer, widget, Clipboard, Layout, Shell, Widget};
use iced::{Element, Event, Length, Point, Rectangle, Size, Theme, Vector};

const HOLD: f32 = 1.0 / 64.0;

pub(crate) fn snap<'a, Message: 'a>(content: impl Into<Element<'a, Message>>, density: f32) -> Element<'a, Message> {
    let density = if density.is_finite() && density > 0.0 { density } else { 1.0 };

    Element::new(Snapped { content: content.into(), density })
}

struct Snapped<'a, Message> {
    content: Element<'a, Message>,
    density: f32,
}

fn seat(at: f32, density: f32) -> f32 {
    (at * density).round() / density
}

fn settled(node: &layout::Node, density: f32) -> layout::Node {
    let bounds = node.bounds();
    let children = node.children().iter().map(|child| settled(child, density)).collect();

    layout::Node::with_children(bounds.size(), children).move_to(Point::new(seat(bounds.x, density), seat(bounds.y, density)))
}

fn rooted(node: &layout::Node, density: f32) -> layout::Node {
    settled(node, density).translate(Vector::new(HOLD / density, HOLD / density))
}

impl<Message> Widget<Message, Theme, iced::Renderer> for Snapped<'_, Message> {
    fn tag(&self) -> widget::tree::Tag {
        self.content.as_widget().tag()
    }

    fn state(&self) -> widget::tree::State {
        self.content.as_widget().state()
    }

    fn children(&self) -> Vec<widget::Tree> {
        self.content.as_widget().children()
    }

    fn diff(&self, tree: &mut widget::Tree) {
        self.content.as_widget().diff(tree);
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(&mut self, tree: &mut widget::Tree, renderer: &iced::Renderer, limits: &layout::Limits) -> layout::Node {
        let node = self.content.as_widget_mut().layout(tree, renderer, limits);

        rooted(&node, self.density)
    }

    fn operate(&mut self, tree: &mut widget::Tree, layout: Layout<'_>, renderer: &iced::Renderer, operation: &mut dyn widget::Operation) {
        self.content.as_widget_mut().operate(tree, layout, renderer, operation);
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
        self.content.as_widget_mut().update(tree, event, layout, cursor, renderer, clipboard, shell, viewport);
    }

    fn mouse_interaction(&self, tree: &widget::Tree, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, renderer: &iced::Renderer) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(tree, layout, cursor, viewport, renderer)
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
        self.content.as_widget().draw(tree, renderer, theme, style, layout, cursor, viewport);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut widget::Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, iced::Renderer>> {
        self.content.as_widget_mut().overlay(tree, layout, renderer, viewport, translation)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn walk(node: &layout::Node, origin: Point, seen: &mut Vec<Point>) {
        let at = Point::new(origin.x + node.bounds().x, origin.y + node.bounds().y);

        seen.push(at);

        for child in node.children() {
            walk(child, at, seen);
        }
    }

    fn cell(left: f32, top: f32) -> layout::Node {
        let label = layout::Node::new(Size::new(40.0, 14.3)).move_to(Point::new(3.3, 4.85));
        let button = layout::Node::with_children(Size::new(100.0, 24.0), vec![label]).move_to(Point::new(0.5, 59.2));

        layout::Node::with_children(Size::new(100.0, 83.2), vec![button]).move_to(Point::new(left, top))
    }

    #[test]
    fn every_box_lands_on_a_whole_pixel() {
        for density in [1.0, 1.25, 1.5, 2.0] {
            let mut seen = Vec::new();

            walk(&rooted(&cell(241.25, 19.6), density), Point::ORIGIN, &mut seen);

            for at in seen {
                for edge in [at.x, at.y] {
                    let pixel = edge * density - HOLD;

                    assert!((pixel - pixel.round()).abs() < 1e-3, "{edge} at {density}x is between two pixels");
                }
            }
        }
    }

    #[test]
    fn a_label_sits_the_same_inside_its_box_wherever_the_box_is() {
        let inside = |top: f32| {
            let mut seen = Vec::new();

            walk(&rooted(&cell(0.0, top), 1.0), Point::ORIGIN, &mut seen);

            seen[2].y - seen[1].y
        };

        // the box that showed its label a pixel high sat on a .6
        for top in [0.0, 0.2, 0.5, 0.6, 0.85] {
            assert!((inside(top) - 5.0).abs() < 1e-3, "the label moved inside a box at {top}");
        }
    }
}

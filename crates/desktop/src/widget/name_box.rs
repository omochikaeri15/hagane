use iced::advanced::text::{self, Paragraph as _, Renderer as _};
use iced::advanced::widget::{self, Tree};
use iced::advanced::{layout, mouse, renderer, Layout, Widget};
use iced::alignment::Vertical;
use iced::font::Weight;
use iced::{Element, Font, Length, Pixels, Rectangle, Renderer as IcedRenderer, Size, Theme};

use foundry::common::layout::fit::{self, Shape};

use crate::common::glyphs;

type RendererParagraph = <IcedRenderer as text::Renderer>::Paragraph;

#[derive(Default)]
struct Fitted {
    key: Option<(String, f32)>,
    paragraph: RendererParagraph,
}

fn strong(font: Font) -> Font {
    Font { weight: Weight::Bold, ..font }
}

fn lines(paragraph: &RendererParagraph, size: f32) -> f32 {
    let line_height = text::LineHeight::default().to_absolute(Pixels(size)).0;

    (paragraph.min_bounds().height / line_height).round()
}

pub fn name_box<'a, Message: 'a>(name_text: impl Into<String>, width: f32, height: f32, wrap_width: f32) -> Element<'a, Message> {
    Element::new(NameBox { content: name_text.into(), width, height, wrap_width })
}

struct NameBox {
    content: String,
    width: f32,
    height: f32,
    wrap_width: f32,
}

impl<Message> Widget<Message, Theme, IcedRenderer> for NameBox {
    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<Fitted>()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(Fitted::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fixed(self.width), Length::Fixed(self.height))
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &IcedRenderer, limits: &layout::Limits) -> layout::Node {
        layout::sized(limits, Length::Fixed(self.width), Length::Fixed(self.height), |limits| {
            let bounds = limits.max();
            let state = tree.state.downcast_mut::<Fitted>();

            let fresh = state
                .key
                .as_ref()
                .is_some_and(|(held, wrapped)| held == &self.content && *wrapped == self.wrap_width);

            if fresh {
                return bounds;
            }

            let font = strong(renderer.default_font());
            let shaping = glyphs::shaping(&self.content);
            let shape = |content: &str, size: f32, wrapping: text::Wrapping| {
                RendererParagraph::with_text(text::Text {
                    content,
                    bounds: Size::new(self.wrap_width, f32::INFINITY),
                    size: Pixels(size),
                    line_height: text::LineHeight::default(),
                    font,
                    align_x: text::Alignment::Left,
                    align_y: Vertical::Center,
                    shaping,
                    wrapping,
                })
            };

            let fitted = fit::name(&self.content, self.wrap_width, |content, size| {
                let candidate = shape(content, size, text::Wrapping::WordOrGlyph);
                let whole = shape(content, size, text::Wrapping::Word);

                Shape { lines: lines(&candidate, size), width: candidate.min_bounds().width, split: whole.min_bounds().width > self.wrap_width }
            });
            let paragraph = shape(&fitted.text, fitted.size, text::Wrapping::WordOrGlyph);

            state.paragraph = paragraph;
            state.key = Some((self.content.clone(), self.wrap_width));

            bounds
        })
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut IcedRenderer,
        _theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let fitted = tree.state.downcast_ref::<Fitted>();

        widget::text::draw(
            renderer,
            style,
            layout.bounds(),
            &fitted.paragraph,
            widget::text::Style { color: None },
            viewport,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{strong, RendererParagraph};
    use crate::common::glyphs;
    use foundry::common::layout::fit::{self, Shape};
    use foundry::common::layout::{NAME_LARGEST, NAME_LINES, NAME_WRAP};
    use iced::advanced::text::{self, Paragraph as _};
    use iced::alignment::Vertical;
    use iced::widget::text::{Shaping, Wrapping};
    use iced::{Font, Pixels, Size};

    fn measured(content: &str, size: f32, wrap: f32, wrapping: text::Wrapping) -> Size {
        RendererParagraph::with_text(text::Text {
            content,
            bounds: Size::new(wrap, f32::INFINITY),
            size: Pixels(size),
            line_height: text::LineHeight::default(),
            font: strong(Font::DEFAULT),
            align_x: text::Alignment::Left,
            align_y: Vertical::Center,
            shaping: glyphs::shaping(content),
            wrapping,
        })
        .min_bounds()
    }

    fn shaped(content: &str, size: f32) -> Shape {
        let whole = measured(content, size, NAME_WRAP, Wrapping::WordOrGlyph);
        let line = text::LineHeight::default().to_absolute(Pixels(size)).0;

        let unsplit = measured(content, size, NAME_WRAP, Wrapping::Word);

        Shape { lines: (whole.height / line).round(), width: whole.width, split: unsplit.width > NAME_WRAP }
    }

    // The shrink-to-fit loop re-shapes the name at every candidate size, and it used to
    // ask for Advanced every time. A middle dot in a unit's name is enough to make that
    // the uncached font-database walk, paid this many times over, on every layout.
    #[test]
    fn a_decorative_dot_in_a_name_does_not_earn_advanced_shaping() {
        assert_eq!(glyphs::shaping("Kitaro Cat \u{00b7} Nezumi-Otoko Cat"), Shaping::Basic);
        assert_eq!(glyphs::shaping("\u{9b3c}\u{592a}\u{90ce}\u{30cd}\u{30b3}"), Shaping::Auto);
    }

    // A name with no break in it stayed on one line at full size, so the line-count
    // check called it a fit and it drew straight out of the box.
    #[test]
    fn an_unbreakable_name_is_wrapped_and_shrunk_rather_than_overflowing() {
        let name = "orbital anihhilator ragnarokssssssssssssssssss";
        let width = |wrapping| measured(name, NAME_LARGEST, NAME_WRAP, wrapping).width;

        assert!(
            width(Wrapping::Word) > NAME_WRAP,
            "the old wrapping left the long token whole, which is what escaped the box",
        );
        assert!(width(Wrapping::WordOrGlyph) <= NAME_WRAP, "glyph fallback keeps it inside the wrap width");

        let fitted = fit::name(name, NAME_WRAP, shaped);

        assert!(shaped(&fitted.text, fitted.size).width <= NAME_WRAP);
    }

    // Japanese has no spaces to break on, so a long name takes its second line
    // before it gives up any size.
    #[test]
    fn a_japanese_name_takes_two_lines_before_it_shrinks() {
        let name = "\u{30cd}\u{30b3}".repeat(5);
        let fitted = fit::name(&name, NAME_WRAP, shaped);

        assert_eq!(fitted.size, NAME_LARGEST);
        assert_eq!(shaped(&name, fitted.size).lines, NAME_LINES, "ten kana at full size belong on two lines");
    }

    #[test]
    fn the_fitting_loop_is_worth_caching() {
        let steps = fit::sizes().count();

        assert!(steps > 20, "the fit costs {steps} shapes, so it must not run every layout");
    }
}

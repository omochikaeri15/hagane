use unicode_linebreak::linebreaks;

use crate::common::text::glyphs::breakable;

use super::{NAME_LARGEST, NAME_LINES, NAME_SMALLEST, NAME_STEP, NAME_UNBROKEN_LINES};

const CUT_LINES: f32 = 5.0;
const ELLIPSIS: &str = "...";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub lines: f32,
    pub width: f32,
    pub split: bool,
}

impl Shape {
    pub fn fits(&self, allowed: f32, wrap: f32) -> bool {
        !self.split && self.lines <= allowed && self.width <= wrap
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Fitted {
    pub text: String,
    pub size: f32,
}

pub fn allowed(name: &str) -> f32 {
    if breakable(name) { NAME_LINES } else { NAME_UNBROKEN_LINES }
}

pub fn sizes() -> impl Iterator<Item = f32> {
    let steps = ((NAME_LARGEST - NAME_SMALLEST) / NAME_STEP) as usize;

    (0..=steps).map(|step| NAME_LARGEST - step as f32 * NAME_STEP)
}

pub fn middle(glyphs: &[char], keep: usize) -> String {
    if keep >= glyphs.len() {
        return glyphs.iter().collect();
    }

    let head = keep.div_ceil(2);
    let tail = keep - head;

    glyphs[..head].iter().copied().chain(ELLIPSIS.chars()).chain(glyphs[glyphs.len() - tail..].iter().copied()).collect()
}

fn clipped(content: &str, size: f32, measure: &impl Fn(&str, f32) -> Shape) -> String {
    let glyphs: Vec<char> = content.chars().collect();
    let mut least = 0;
    let mut most = glyphs.len();

    while least < most {
        let keep = least.midpoint(most + 1);

        match measure(&middle(&glyphs, keep), size).lines < CUT_LINES {
            true => least = keep,
            false => most = keep - 1,
        }
    }

    middle(&glyphs, least)
}

pub fn wrapped(text: &str, wrap: f32, advance: impl Fn(char) -> f32) -> Vec<String> {
    let width = |held: &str| held.chars().map(&advance).sum::<f32>();
    let mut lines = Vec::new();
    let mut line = String::new();
    let mut from = 0;

    for (to, _) in linebreaks(text) {
        let word = &text[from..to];
        let solid = width(word.trim_end());

        from = to;

        if width(&line) + solid <= wrap {
            line.push_str(word);
            continue;
        }

        if !line.trim_end().is_empty() {
            lines.push(line.trim_end().to_owned());
        }

        line.clear();

        if solid <= wrap {
            line.push_str(word);
            continue;
        }

        for glyph in word.chars() {
            if !line.is_empty() && width(&line) + advance(glyph) > wrap {
                lines.push(std::mem::take(&mut line));
            }

            line.push(glyph);
        }
    }

    if lines.is_empty() || !line.trim_end().is_empty() {
        lines.push(line.trim_end().to_owned());
    }

    lines
}

pub fn shape(text: &str, wrap: f32, advance: impl Fn(char) -> f32) -> Shape {
    let span = |held: &str| held.chars().map(&advance).sum::<f32>();
    let lines = wrapped(text, wrap, &advance);
    let width = lines.iter().map(|line| span(line)).fold(0.0, f32::max);
    let (split, _) = linebreaks(text).fold((false, 0), |(split, from), (to, _)| (split || span(text[from..to].trim_end()) > wrap, to));

    Shape { lines: lines.len() as f32, width, split }
}

pub fn name(content: &str, wrap: f32, measure: impl Fn(&str, f32) -> Shape) -> Fitted {
    let allowed = allowed(content);
    let size = sizes().find(|size| measure(content, *size).fits(allowed, wrap)).unwrap_or(NAME_SMALLEST);

    match measure(content, size).lines < CUT_LINES {
        true => Fitted { text: content.to_owned(), size },
        false => Fitted { text: clipped(content, size, &measure), size },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // a stand-in renderer: every glyph is 0.6 of the size wide and breaks anywhere
    fn blocky(wrap: f32) -> impl Fn(&str, f32) -> Shape {
        move |text, size| {
            let wide = text.chars().count() as f32 * size * 0.6;

            Shape { lines: (wide / wrap).ceil().max(1.0), width: wide.min(wrap), split: false }
        }
    }

    #[test]
    fn a_short_name_keeps_the_largest_size() {
        assert_eq!(name("Cat", 145.0, blocky(145.0)), Fitted { text: "Cat".to_owned(), size: NAME_LARGEST });
    }

    // A name with nothing to break on reads worse split mid-word than shrunk, so it is
    // held to one line; one with a space, or any glyph of a script that does not space
    // its words, takes its second line before it gives up any size.
    #[test]
    fn a_name_with_no_break_in_it_shrinks_instead_of_wrapping() {
        assert_eq!(allowed("ragnarokssssssssssssssssss"), NAME_UNBROKEN_LINES);
        assert_eq!(allowed("Orbital Annihilator"), NAME_LINES);
        assert_eq!(allowed(""), NAME_UNBROKEN_LINES);

        let lone = name("ragnarokssss", 145.0, blocky(145.0));
        let spaced = name("ragnarok ssss", 145.0, blocky(145.0));

        assert!(lone.size < spaced.size, "{} against {}", lone.size, spaced.size);
        assert_eq!(spaced.size, NAME_LARGEST);
    }

    // Middle rather than end, because a unit's tail carries the form it belongs to,
    // and ASCII dots rather than one ellipsis glyph, which costs desktop a slow shape.
    #[test]
    fn a_name_too_long_to_shrink_keeps_both_ends() {
        let glyphs: Vec<char> = "Orbital Annihilator Ragnarok".chars().collect();

        assert_eq!(middle(&glyphs, 12), "Orbita...gnarok");
        assert_eq!(middle(&glyphs, glyphs.len()), "Orbital Annihilator Ragnarok");
        assert_eq!(middle(&glyphs, 99), "Orbital Annihilator Ragnarok");

        let long = "word ".repeat(200);
        let fitted = name(&long, 145.0, blocky(145.0));

        assert_eq!(fitted.size, NAME_SMALLEST);
        assert!(fitted.text.contains(ELLIPSIS));
        assert!(blocky(145.0)(&fitted.text, fitted.size).lines < CUT_LINES);
    }

    // A line ends where the text engines end it: between words, between any two
    // ideographs, never before a long vowel mark, and inside a word only when the
    // word alone is wider than the line.
    #[test]
    fn lines_break_where_a_text_engine_breaks_them() {
        let even = |_: char| 10.0;

        assert_eq!(wrapped("Cat Army", 60.0, even), ["Cat", "Army"]);
        assert_eq!(wrapped("Cat Army", 80.0, even), ["Cat Army"]);
        assert_eq!(wrapped("\u{604b}\u{6155}\u{306e}\u{72d0}\u{5a18}", 30.0, even), ["\u{604b}\u{6155}\u{306e}", "\u{72d0}\u{5a18}"]);
        assert_eq!(wrapped("\u{30cd}\u{30b3}\u{30e0}\u{30fc}\u{30c8}", 30.0, even), ["\u{30cd}\u{30b3}", "\u{30e0}\u{30fc}\u{30c8}"]);
        assert_eq!(wrapped("Ragnarok", 30.0, even), ["Rag", "nar", "ok"]);
        assert_eq!(wrapped("", 30.0, even), [""]);
        assert_eq!(shape("Cat Army", 60.0, even), Shape { lines: 2.0, width: 40.0, split: false });
        assert!(shape("Ragnarok", 30.0, even).split);
    }

    // Two lines were allowed, so a first word a little too wide for the line used to
    // drop its last letter onto the second line at full size. A word stays whole for
    // as long as a smaller size can hold it.
    #[test]
    fn a_word_is_shrunk_before_it_is_split() {
        let measure = |text: &str, size: f32| shape(text, 145.0, |_| size * 0.5);
        let fitted = name("Avalokitesvara Cat", 145.0, measure);

        assert_eq!(fitted.size, 20.5);
        assert_eq!(wrapped(&fitted.text, 145.0, |_| fitted.size * 0.5), ["Avalokitesvara", "Cat"]);
    }

    #[test]
    fn the_sizes_run_from_largest_to_smallest() {
        let all: Vec<f32> = sizes().collect();

        assert_eq!(all.first(), Some(&NAME_LARGEST));
        assert_eq!(all.last(), Some(&NAME_SMALLEST));
        assert!(all.windows(2).all(|pair| pair[0] - pair[1] == NAME_STEP));
    }
}

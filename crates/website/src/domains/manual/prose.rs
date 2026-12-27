const BOLD: &str = "**";
const CODE: &str = "`";
const BULLET: &str = "- ";
const STEP: &str = ". ";
const HASH: char = '#';

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Span {
    Plain(&'static str),
    Code(&'static str),
    Bold(Vec<Span>),
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Block {
    Heading(usize, Vec<Span>),
    Paragraph(Vec<Span>),
    Bullets(Vec<Vec<Span>>),
    Steps(Vec<Vec<Span>>),
}

fn opening(text: &str) -> Option<(usize, &'static str)> {
    [BOLD, CODE].into_iter().filter_map(|mark| Some((text.find(mark)?, mark))).min()
}

fn spans(line: &'static str) -> Vec<Span> {
    let mut held = Vec::new();
    let mut rest = line;

    while let Some((at, mark)) = opening(rest) {
        let inside = &rest[at + mark.len()..];
        let Some(end) = inside.find(mark) else {
            break;
        };

        if at > 0 {
            held.push(Span::Plain(&rest[..at]));
        }

        let marked = &inside[..end];

        held.push(if mark == BOLD { Span::Bold(spans(marked)) } else { Span::Code(marked) });
        rest = &inside[end + mark.len()..];
    }

    if !rest.is_empty() {
        held.push(Span::Plain(rest));
    }

    held
}

fn heading(line: &'static str) -> Option<Block> {
    let text = line.trim_start_matches(HASH);
    let level = line.len() - text.len();

    (level > 0).then_some(())?;

    Some(Block::Heading(level, spans(text.strip_prefix(' ')?.trim())))
}

fn step(line: &'static str) -> Option<&'static str> {
    let (number, text) = line.split_once(STEP)?;

    (!number.is_empty() && number.bytes().all(|digit| digit.is_ascii_digit())).then_some(text)
}

pub(super) fn parse(source: &'static str) -> Vec<Block> {
    let mut blocks = Vec::new();

    for line in source.lines().map(str::trim) {
        if let Some(text) = line.strip_prefix(BULLET) {
            match blocks.last_mut() {
                Some(Block::Bullets(items)) => items.push(spans(text)),
                _ => blocks.push(Block::Bullets(vec![spans(text)])),
            }
        } else if let Some(text) = step(line) {
            match blocks.last_mut() {
                Some(Block::Steps(items)) => items.push(spans(text)),
                _ => blocks.push(Block::Steps(vec![spans(text)])),
            }
        } else if let Some(block) = heading(line) {
            blocks.push(block);
        } else if !line.is_empty() {
            blocks.push(Block::Paragraph(spans(line)));
        }
    }

    blocks
}

#[cfg(test)]
mod tests {
    use super::{parse, spans, Block, Span};

    #[test]
    fn a_page_splits_into_its_headings_paragraphs_and_lists() {
        let blocks = parse("# Mods\nYou can.\n\n- One\n- Two\n1. First\n2. Second\n### Edit");

        assert_eq!(
            blocks,
            vec![
                Block::Heading(1, vec![Span::Plain("Mods")]),
                Block::Paragraph(vec![Span::Plain("You can.")]),
                Block::Bullets(vec![vec![Span::Plain("One")], vec![Span::Plain("Two")]]),
                Block::Steps(vec![vec![Span::Plain("First")], vec![Span::Plain("Second")]]),
                Block::Heading(3, vec![Span::Plain("Edit")]),
            ]
        );
    }

    #[test]
    fn bold_text_can_hold_code() {
        assert_eq!(
            spans("**Green `Freeze`:** Lists `units`."),
            vec![
                Span::Bold(vec![Span::Plain("Green "), Span::Code("Freeze"), Span::Plain(":")]),
                Span::Plain(" Lists "),
                Span::Code("units"),
                Span::Plain("."),
            ]
        );
    }

    #[test]
    fn a_mark_that_never_closes_stays_as_typed() {
        assert_eq!(spans("the mark ` alone"), vec![Span::Plain("the mark ` alone")]);
    }
}

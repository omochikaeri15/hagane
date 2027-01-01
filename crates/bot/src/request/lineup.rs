use foundry::systems::loadout::Format;

use super::grammar::spelled;

const TWO_FORMATS: &str = "Pick one format: `png`, `yaml`, or `wikitext`";

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Wanted {
    pub(crate) format: Option<Format>,
    pub(crate) text: bool,
}

fn format_of(word: &str) -> Option<Format> {
    match word {
        "png" | "image" | "img" | "picture" | "p" | "i" => Some(Format::Image),
        "yaml" | "yml" | "y" => Some(Format::Yaml),
        "wikitext" | "wiki" | "wt" | "w" => Some(Format::WikiText),
        _ => None,
    }
}

pub(crate) fn parse(text: &str) -> Result<Wanted, String> {
    let mut wanted = Wanted::default();

    for token in spelled(text).split_whitespace() {
        let word = token.to_lowercase();

        match (word.as_str(), format_of(&word)) {
            ("--text" | "-t", _) => wanted.text = true,
            (_, Some(_)) if wanted.format.is_some() => return Err(TWO_FORMATS.to_owned()),
            (_, Some(format)) => wanted.format = Some(format),
            (_, None) => return Err(format!("`{token}` isn't a format. It's `png`, `yaml`, or `wikitext`")),
        }
    }

    Ok(wanted)
}

#[cfg(test)]
mod tests {
    use super::*;

    // The format and the flag go in either order, in any case, and a phone's long dash still reads as a flag.
    #[test]
    fn a_format_and_the_text_flag_are_read() {
        assert_eq!(parse(""), Ok(Wanted::default()));
        assert_eq!(parse("yaml"), Ok(Wanted { format: Some(Format::Yaml), text: false }));
        assert_eq!(parse("-t WikiText"), Ok(Wanted { format: Some(Format::WikiText), text: true }));
        assert_eq!(parse("wt —text"), Ok(Wanted { format: Some(Format::WikiText), text: true }));
        assert_eq!(parse("PNG"), Ok(Wanted { format: Some(Format::Image), text: false }));
        assert_eq!(parse("--text"), Ok(Wanted { format: None, text: true }));
    }

    // Anything else is said back instead of guessed at.
    #[test]
    fn other_words_are_refused() {
        assert!(parse("yaml png").is_err_and(|reason| reason == TWO_FORMATS));
        assert!(parse("jpeg").is_err_and(|reason| reason.contains("`jpeg`")));
        assert!(parse("yaml please").is_err());
    }
}

use foundry::systems::nameplate::{self, Kind as Plate};

use crate::prose;
use crate::request::grammar::Kind;

use super::Error;
use super::voice::{Post, Voice};

pub(super) const MARKS: &str = "! \" # & ' ( ) + , - . / : < = > ? @";

const STAGE_FILE: &str = "stage_nameplate.png";
const MAP_FILE: &str = "map_nameplate.png";
const SHOWN: usize = 12;
const BACKTICK: &str = "a backtick";

fn listed(refused: &[char]) -> String {
    let shown: Vec<String> = refused
        .iter()
        .take(SHOWN)
        .map(|glyph| match glyph {
            '`' => BACKTICK.to_owned(),
            glyph => format!("`{glyph}`"),
        })
        .collect();

    match refused.len() > SHOWN {
        true => format!("{} and more", shown.join(" ")),
        false => shown.join(" "),
    }
}

pub(super) async fn serve_plate(voice: Voice<'_>, kind: Kind, text: &str) -> Result<(), Error> {
    let prose = voice.prose();

    let (plate, name) = match kind {
        Kind::Map => (Plate::Map, MAP_FILE),
        Kind::Cat | Kind::Enemy | Kind::Stage => (Plate::Stage, STAGE_FILE),
    };

    let refused = nameplate::refused(plate, text);

    if !refused.is_empty() {
        return voice.say(prose::PLATE_UNDRAWN.filled(prose, &[("glyphs", &listed(&refused)), ("marks", MARKS)])).await;
    }

    match nameplate::draw(plate, &nameplate::accepted(plate, text)).and_then(|drawn| nameplate::encode(&drawn)) {
        Some(bytes) => voice.post(Post::file(bytes, name.to_owned())).await.map(|_| ()),
        None => voice.say(prose::PLATE_BARE.said(prose)).await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Help and the refusal both quote the symbols the lettering has, so the quote has to be what the sheets really hold.
    #[test]
    fn the_quoted_symbols_are_the_sheets_own() {
        for plate in [Plate::Stage, Plate::Map] {
            let held: Vec<String> = nameplate::marks(plate).iter().map(char::to_string).collect();

            assert_eq!(held.join(" "), MARKS);
        }
    }

    #[test]
    fn a_long_refusal_is_cut_short() {
        assert_eq!(listed(&['%', '`']), "`%` a backtick");
        assert!(listed(&('a'..='z').collect::<Vec<_>>()).ends_with("`l` and more"));
    }
}

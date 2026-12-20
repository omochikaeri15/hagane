use std::hash::{BuildHasher, RandomState};

use super::prose::Prose;

pub(crate) const ENEMIES: &str = "{enemies}";
pub(crate) const USUAL: &str = "Doges";

const HUMAN: [&str; 5] = [
    "Hi! What can I get for you?",
    "Hello there! Need a cat, an enemy or a stage?",
    "Hey! Good to see you",
    "Hey hey! Got a favorite cat yet?",
    "Oh, hi! I was just counting {enemies}",
];
const TSUNDERE: [&str; 6] = [
    "H-Hi... what do you want?!",
    "Oh, it's you. I-It's not like I was waiting for you to say hi or anything!",
    "Hmph! Took you long enough to say hi, dummy!",
    "Hi. There, I said it! Happy now?!",
    "D-Don't just say hi out of nowhere! You startled me, baka!",
    "Great, you made me lose count of the {enemies}! N-Not that I was counting them for you, baka!",
];

fn random<T: Copy>(held: &[T]) -> Option<T> {
    held.get(RandomState::new().hash_one(()) as usize % held.len().max(1)).copied()
}

pub(crate) fn said(prose: Prose) -> &'static str {
    let held: &[&str] = match prose {
        Prose::Human => &HUMAN,
        Prose::Tsundere => &TSUNDERE,
    };

    random(held).unwrap_or_default()
}

fn english(name: &str) -> bool {
    let mut letters = name.chars().filter(|letter| letter.is_alphabetic()).peekable();

    letters.peek().is_some() && letters.all(|letter| letter.is_ascii())
}

fn plural(name: &str) -> String {
    let bare = name.split(" (").next().unwrap_or(name).replace('"', "");
    let bare = bare.trim_end_matches(|letter: char| !letter.is_alphanumeric());

    if bare.ends_with(['s', 'S']) { bare.to_owned() } else { format!("{bare}s") }
}

pub(crate) fn herd<'a>(names: impl Iterator<Item = &'a str>) -> Option<String> {
    random(&names.filter(|name| english(name)).collect::<Vec<_>>()).map(plural)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    // Saying hi enough times hears every greeting of your own voice and none of the other's.
    #[test]
    fn greetings_are_drawn_from_your_own_voice() {
        for (prose, held) in [(Prose::Human, HUMAN.as_slice()), (Prose::Tsundere, TSUNDERE.as_slice())] {
            let heard: BTreeSet<&str> = (0..1000).map(|_| said(prose)).collect();

            assert_eq!(heard, held.iter().copied().collect());
            assert_eq!(held.iter().filter(|line| line.contains(ENEMIES)).count(), 1);
        }
    }

    // The end of a name has to be a letter or a number before it takes an s, and one that has its s keeps it.
    #[test]
    fn a_name_is_counted_in_the_plural() {
        let counted = ["Master A.", "Doctor K.O.", "Gentleman Bros.", "Those Guys", "SV-001", "Codename \"Red Riding\"", "Fireworks Guys (High-Yield)"].map(plural);

        assert_eq!(counted, ["Master As", "Doctor K.Os", "Gentleman Bros", "Those Guys", "SV-001s", "Codename Red Ridings", "Fireworks Guys"]);
    }

    // Enemies with no name, or one nobody translated yet, are never counted.
    #[test]
    fn only_english_names_are_counted() {
        assert_eq!(herd(["", "わんこ", "12周年", "001", "Doge"].into_iter()).as_deref(), Some("Doges"));
        assert_eq!(herd([""].into_iter()), None);
        assert_eq!(herd(std::iter::empty()), None);
    }
}

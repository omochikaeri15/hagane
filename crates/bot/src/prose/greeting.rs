use std::hash::{BuildHasher, RandomState};

use super::Prose;

pub(crate) const ENEMIES: &str = "{enemies}";
pub(crate) const USUAL: &str = "Doges";

const HELLO_HUMAN: [&str; 5] = [
    "Hi! What can I get for you?",
    "Hello there! Need a cat, an enemy, or a stage?",
    "Hey! Good to see you",
    "Hey hey! Got a favorite cat yet?",
    "Oh, hi! I was just counting {enemies}",
];
const HELLO_TSUNDERE: [&str; 6] = [
    "H-Hi... what do you want?!",
    "Oh, it's you. I-It's not like I was waiting for you to say hi or anything!",
    "Hmph! Took you long enough to say hi, dummy!",
    "Hi. There, I said it! Happy now?!",
    "D-Don't just say hi out of nowhere! You startled me, baka!",
    "Great, you made me lose count of the {enemies}! N-Not that I was counting them for you, baka!",
];
const BYE_HUMAN: [&str; 5] = [
    "Bye! Come back anytime",
    "See you later! I'll keep the cats warm for you",
    "Bye bye! Good luck on your next stage",
    "Take care! Don't stay away too long",
    "Bye! I'll hold off the {enemies} until you're back",
];
const BYE_TSUNDERE: [&str; 6] = [
    "L-Leaving already? F-Fine, go! See if I care!",
    "Hmph! Bye, then. It's not like I'll miss you or anything!",
    "Bye. D-Don't take forever to come back, baka!",
    "Go on, leave! I-I wasn't enjoying the company anyway!",
    "W-Wait, you're going? ...Whatever. Bye, dummy!",
    "Fine, leave me here with all these {enemies}! I-I can handle them myself, baka!",
];

pub(crate) struct Lines {
    human: &'static [&'static str],
    tsundere: &'static [&'static str],
}

pub(crate) const HELLO: Lines = Lines { human: &HELLO_HUMAN, tsundere: &HELLO_TSUNDERE };
pub(crate) const BYE: Lines = Lines { human: &BYE_HUMAN, tsundere: &BYE_TSUNDERE };

fn random<T: Copy>(held: &[T]) -> Option<T> {
    held.get(RandomState::new().hash_one(()) as usize % held.len().max(1)).copied()
}

impl Lines {
    pub(crate) fn said(&self, prose: Prose) -> &'static str {
        let held = match prose {
            Prose::Human => self.human,
            Prose::Tsundere => self.tsundere,
        };

        random(held).unwrap_or_default()
    }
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

    // Saying hi or bye enough times hears every line of your own voice and none of the other's.
    #[test]
    fn greetings_are_drawn_from_your_own_voice() {
        for (lines, prose, held) in [
            (&HELLO, Prose::Human, HELLO_HUMAN.as_slice()),
            (&HELLO, Prose::Tsundere, HELLO_TSUNDERE.as_slice()),
            (&BYE, Prose::Human, BYE_HUMAN.as_slice()),
            (&BYE, Prose::Tsundere, BYE_TSUNDERE.as_slice()),
        ] {
            let heard: BTreeSet<&str> = (0..1000).map(|_| lines.said(prose)).collect();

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

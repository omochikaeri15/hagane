use poise::{BoxFuture, serenity_prelude as serenity};

use crate::people::prefs;

use super::{Data, Error};

pub(super) fn invocation<'a>(ctx: &'a serenity::Context, msg: &'a serenity::Message, data: &'a Data) -> BoxFuture<'a, Result<Option<&'a str>, Error>> {
    Box::pin(async move {
        let chosen = data.book.prefix(msg.author.id.get());
        let length = prefix_length(&msg.content, chosen.as_deref(), ctx.cache.current_user().id, msg.guild_id.is_none(), msg.referenced_message.as_ref().map(|reply| reply.author.id));

        Ok(length.and_then(|length| msg.content.get(..length)))
    })
}

fn led(text: &str, prefix: &str) -> Option<usize> {
    let (mut rest, mut want, mut read) = (text, prefix, false);

    loop {
        (rest, want) = (rest.trim_start_matches(prefs::SELECTOR), want.trim_start_matches(prefs::SELECTOR));

        if want.is_empty() {
            return read.then_some(text.len() - rest.len());
        }

        let (took, wanted) = match (prefs::emoji(rest), prefs::emoji(want)) {
            (Some(sent), Some(held)) if sent.id == held.id => (sent.len, held.len),
            (Some(sent), None) if prefs::shortcode(want).is_some_and(|name| name.eq_ignore_ascii_case(sent.name)) => (sent.len, sent.name.len() + 2),
            (None, Some(held)) if prefs::shortcode(rest).is_some_and(|name| name.eq_ignore_ascii_case(held.name)) => (held.name.len() + 2, held.len),
            _ => {
                let (typed, kept) = (rest.chars().next()?, want.chars().next()?);

                if !typed.eq_ignore_ascii_case(&kept) {
                    return None;
                }

                (typed.len_utf8(), kept.len_utf8())
            }
        };

        (rest, want, read) = (rest.get(took..)?, want.get(wanted..)?, true);
    }
}

fn opening(text: &str, chosen: Option<&str>) -> Option<usize> {
    chosen.into_iter().chain([prefs::PREFIX]).filter_map(|prefix| led(text, prefix)).max()
}

fn closing_line(content: &str, chosen: Option<&str>) -> Option<usize> {
    let body = content.trim_end();
    let line = body.rfind('\n').map_or(0, |at| at + 1);
    let text = body.get(line..)?.trim_start();

    opening(text, chosen).map(|length| body.len() - text.len() + length)
}

fn prefix_length(content: &str, chosen: Option<&str>, me: serenity::UserId, direct: bool, replied_to: Option<serenity::UserId>) -> Option<usize> {
    let text = content.trim_start();
    let leading = content.len() - text.len();

    if let Some(length) = opening(text, chosen) {
        return Some(leading + length);
    }

    if let Some(length) = closing_line(content, chosen) {
        return Some(length);
    }

    for mention in [format!("<@{me}>"), format!("<@!{me}>")] {
        if text.starts_with(mention.as_str()) {
            return Some(leading + mention.len());
        }
    }

    (direct || replied_to == Some(me)).then_some(leading)
}

pub(super) fn unasked(prefix: &str) -> bool {
    prefix.trim().is_empty()
}

pub(super) fn prefix_of(data: &Data, user: u64) -> String {
    data.book.prefix(user).map_or_else(|| prefs::PREFIX.to_owned(), |chosen| prefs::shown(&chosen))
}

pub(super) fn unprefixed<'a>(data: &Data, user: u64, word: &'a str) -> &'a str {
    let chosen = data.book.prefix(user);

    opening(word, chosen.as_deref()).and_then(|length| word.get(length..)).unwrap_or(word)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: serenity::UserId = serenity::UserId::new(42);
    const SOMEONE: serenity::UserId = serenity::UserId::new(7);

    // Poise wants the prefix itself back and strips it on its own, so check what it is left with.
    fn rest(content: &str, direct: bool, replied_to: Option<serenity::UserId>) -> Option<&str> {
        prefix_length(content, None, ME, direct, replied_to).map(|length| content[length..].trim_start())
    }

    #[test]
    fn every_way_in_reaches_the_command() {
        assert_eq!(rest("hg!cat 25", false, None), Some("cat 25"));
        assert_eq!(rest("Hg! cat 25", false, None), Some("cat 25"));
        assert_eq!(rest("  hg!cat 25", false, None), Some("cat 25"));
        assert_eq!(rest("<@42> cat 25", false, None), Some("cat 25"));
        assert_eq!(rest("<@!42>cat 25", false, None), Some("cat 25"));
        assert_eq!(rest("cat 25", true, None), Some("cat 25"));
        assert_eq!(rest("cat 25", false, Some(ME)), Some("cat 25"));
        assert_eq!(prefix_length("hg!cat 25", None, ME, false, None).map(|length| &"hg!cat 25"[..length]), Some("hg!"));
    }

    // A remark first and the command on the last line is still a command. Only the last line counts,
    // so the request is never mixed with chat and a list of example commands is left alone.
    #[test]
    fn a_command_may_close_a_message() {
        assert_eq!(rest("hey, look!\nhg!c 005", false, None), Some("c 005"));
        assert_eq!(rest("hey, look!\n\n  Hg!c 005", false, None), Some("c 005"));
        assert_eq!(rest("hey, look!\nhg!c 005\n \n", false, None), Some("c 005\n \n"), "blank lines under it do not hide it");
        assert_eq!(rest("hey\nhg!c 005", true, None), Some("c 005"), "in a DM the command still wins over the bare text");
        assert_eq!(rest("<@42> hey\nhg!c 005", false, None), Some("c 005"));
        assert_eq!(rest("try hg!c 005", false, None), None, "mid-line is only talk");
        assert_eq!(rest("use these:\nhg!c 005\nthey are neat", false, None), None);
        assert_eq!(rest("like this:\n```\nhg!c 005\n```", false, None), None);
        assert_eq!(rest("hg!c 005\nlook at him", false, None), Some("c 005\nlook at him"), "a leading command reads on as it always did");
    }

    fn after<'a>(content: &'a str, chosen: &str) -> Option<&'a str> {
        prefix_length(content, Some(chosen), ME, false, None).map(|length| content[length..].trim_start())
    }

    // Someone's own prefix works beside hg!, never instead of it, so a prefix that went wrong can't lock them out.
    #[test]
    fn a_chosen_prefix_joins_the_default() {
        assert_eq!(after("haganecat 25", "hagane"), Some("cat 25"));
        assert_eq!(after("Hagane cat 25", "hagane"), Some("cat 25"));
        assert_eq!(after("<@42> cat 25", "hagane"), Some("cat 25"));
        assert_eq!(after("hg!cat 25", "hagane"), Some("cat 25"));
        assert_eq!(after("hey\nHG!c 005", "hagane"), Some("c 005"));
        assert_eq!(after("hg!cat 25", "h"), Some("cat 25"), "the longer of the two is the one that was meant");
        assert_eq!(after("hg!!cat 25", "hg!!"), Some("cat 25"));
        assert_eq!(after("ねこcat", "ねこ"), Some("cat"));
        assert_eq!(after("猫", "ねこ"), None);
        assert_eq!(after("cat 25", "\u{FE0F}"), None, "a prefix nobody can see is no prefix");
    }

    // The settings form keeps :hi: as text while chat sends the emoji itself, so one has to answer to the other.
    #[test]
    fn an_emoji_prefix_reads_however_discord_sends_it() {
        assert_eq!(after("<:hi:111>cat 25", ":hi:"), Some("cat 25"));
        assert_eq!(after("<a:Hi:222> cat 25", ":hi:"), Some("cat 25"), "any emoji by that name");
        assert_eq!(after(":hi:cat 25", ":hi:"), Some("cat 25"));
        assert_eq!(after("<:hello:111>cat 25", ":hi:"), None);
        assert_eq!(after("<:renamed:111>cat 25", "<:hi:111>"), Some("cat 25"), "the ID is the emoji, the name can change");
        assert_eq!(after("<:hi:333>cat 25", "<:hi:111>"), None);
        assert_eq!(after(":hi:cat 25", "<:hi:111>"), Some("cat 25"));
        assert_eq!(after("hey\n<:hi:111>c 005", ":hi:!"), None);
        assert_eq!(after("hey\n<:hi:111>!c 005", ":hi:!"), Some("c 005"));
        assert_eq!(after("❤\u{FE0F}cat 25", "❤"), Some("cat 25"));
        assert_eq!(after("❤cat 25", "❤\u{FE0F}"), Some("cat 25"));
        assert_eq!(after("🐱cat 25", "🐱"), Some("cat 25"));
        assert_eq!(after("🐶cat 25", "🐱"), None);
    }

    // A reply or a DM has no prefix, so text that only happens to start with a command word is chat, not a request to complain about.
    #[test]
    fn only_a_typed_prefix_makes_a_request() {
        let prefix = |content: &'static str, direct: bool, replied_to: Option<serenity::UserId>| prefix_length(content, None, ME, direct, replied_to).map(|length| &content[..length]);

        assert_eq!(prefix("I didnt want that", false, Some(ME)).map(unasked), Some(true));
        assert_eq!(prefix("  invite me please", true, None).map(unasked), Some(true));
        assert_eq!(prefix("hg!i didnt want that", false, Some(ME)).map(unasked), Some(false));
        assert_eq!(prefix("<@42> invite me please", false, None).map(unasked), Some(false));
    }

    // Ordinary chat must never be read as a command.
    #[test]
    fn plain_chat_is_left_alone() {
        assert_eq!(rest("cat 25", false, None), None);
        assert_eq!(rest("cat 25", false, Some(SOMEONE)), None);
        assert_eq!(rest("!hg cat 25", false, None), None);
        assert_eq!(rest("<@7> cat 25", false, None), None);
    }
}

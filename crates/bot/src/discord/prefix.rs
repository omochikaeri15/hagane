use poise::{BoxFuture, serenity_prelude as serenity};

use crate::people::prefs;

use super::{Data, Error};

pub(super) fn invocation<'a>(ctx: &'a serenity::Context, msg: &'a serenity::Message, data: &'a Data) -> BoxFuture<'a, Result<Option<&'a str>, Error>> {
    Box::pin(async move {
        let chosen = data.book.prefix(msg.author.id.get());
        let prefix = chosen.as_deref().unwrap_or(prefs::PREFIX);
        let length = prefix_length(&msg.content, prefix, ctx.cache.current_user().id, msg.guild_id.is_none(), msg.referenced_message.as_ref().map(|reply| reply.author.id));

        Ok(length.and_then(|length| msg.content.get(..length)))
    })
}

fn closing_line(content: &str, prefix: &str) -> Option<usize> {
    let body = content.trim_end();
    let line = body.rfind('\n').map_or(0, |at| at + 1);
    let text = body.get(line..)?.trim_start();
    let start = body.len() - text.len();

    text.get(..prefix.len()).is_some_and(|head| head.eq_ignore_ascii_case(prefix)).then_some(start + prefix.len())
}

fn prefix_length(content: &str, prefix: &str, me: serenity::UserId, direct: bool, replied_to: Option<serenity::UserId>) -> Option<usize> {
    let text = content.trim_start();
    let leading = content.len() - text.len();

    if text.get(..prefix.len()).is_some_and(|head| head.eq_ignore_ascii_case(prefix)) {
        return Some(leading + prefix.len());
    }

    if let Some(length) = closing_line(content, prefix) {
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
    data.book.prefix(user).unwrap_or_else(|| prefs::PREFIX.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: serenity::UserId = serenity::UserId::new(42);
    const SOMEONE: serenity::UserId = serenity::UserId::new(7);

    // Poise wants the prefix itself back and strips it on its own, so check what it is left with.
    fn rest(content: &str, direct: bool, replied_to: Option<serenity::UserId>) -> Option<&str> {
        prefix_length(content, prefs::PREFIX, ME, direct, replied_to).map(|length| content[length..].trim_start())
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
        assert_eq!(prefix_length("hg!cat 25", prefs::PREFIX, ME, false, None).map(|length| &"hg!cat 25"[..length]), Some("hg!"));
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

    // Someone's own prefix takes the place of hg!, which then reads as plain chat for them.
    #[test]
    fn a_chosen_prefix_replaces_the_default() {
        let chosen = |content: &'static str| prefix_length(content, "hagane", ME, false, None).map(|length| content[length..].trim_start());

        assert_eq!(chosen("haganecat 25"), Some("cat 25"));
        assert_eq!(chosen("Hagane cat 25"), Some("cat 25"));
        assert_eq!(chosen("<@42> cat 25"), Some("cat 25"));
        assert_eq!(chosen("hg!cat 25"), None);
        assert_eq!(prefix_length("ねこcat", "ねこ", ME, false, None), Some("ねこ".len()));
        assert_eq!(prefix_length("猫", "ねこ", ME, false, None), None);
    }

    // A reply or a DM has no prefix, so text that only happens to start with a command word is chat, not a request to complain about.
    #[test]
    fn only_a_typed_prefix_makes_a_request() {
        let prefix = |content: &'static str, direct: bool, replied_to: Option<serenity::UserId>| prefix_length(content, prefs::PREFIX, ME, direct, replied_to).map(|length| &content[..length]);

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

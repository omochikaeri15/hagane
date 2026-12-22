use poise::serenity_prelude as serenity;
use tracing::{debug, error};

use foundry::systems::loadout::Format;

use crate::export::lineup::{self, Body, Made};
use crate::prose;
use crate::request::lineup as asked;

use super::{Context, Error, blocking, open};
use super::prefix::{prefix_of, unasked};
use super::voice::{Post, Voice};

const FILE_LIMIT: u32 = 8 * 1024 * 1024;
const MEGABYTE: u32 = 1024 * 1024;
const MESSAGE_LIMIT: usize = 2000;
const FENCE: &str = "```";
const YAML_FENCE: &str = "yaml";

fn replied<'a>(ctx: Context<'a>) -> Option<&'a serenity::Attachment> {
    match ctx {
        poise::Context::Prefix(typed) => typed.msg.referenced_message.as_ref().and_then(|held| held.attachments.first()),
        poise::Context::Application(_) => None,
    }
}

fn fenced(format: Format, body: &str) -> Option<String> {
    let tongue = if format == Format::Yaml { YAML_FENCE } else { "" };
    let text = format!("{FENCE}{tongue}\n{body}\n{FENCE}");

    (!body.contains(FENCE) && text.chars().count() <= MESSAGE_LIMIT).then_some(text)
}

fn posted(made: Made, text: bool, prose: prose::Prose) -> Post {
    match made.body {
        Body::Picture(bytes) => Post::file(bytes, made.name),
        Body::Text(body) => match fenced(made.format, &body).filter(|_| text) {
            Some(shown) => Post::text(shown),
            None if text => Post { text: prose::LINEUP_LONG.said(prose).to_owned(), ..Post::file(body.into_bytes(), made.name) },
            None => Post::file(body.into_bytes(), made.name),
        },
    }
}

pub(super) async fn transmuted(ctx: Context<'_>, file: Option<&serenity::Attachment>, request: &str) -> Result<(), Error> {
    let voice = Voice::Command(ctx);
    let owner = ctx.author().id.get();
    let prefs = ctx.data().book.get(owner);
    let prefix = prefix_of(ctx.data(), owner);
    let wanted = match asked::parse(request) {
        Ok(wanted) => wanted,
        Err(_) if unasked(ctx.prefix()) => {
            debug!("Chat that only opened with the lineup command was left alone");
            return Ok(());
        }
        Err(reason) => return voice.say(prose::SEE_HELP.filled(prefs.prose, &[("reason", &reason), ("prefix", &prefix)])).await,
    };

    let Some(file) = file.or_else(|| replied(ctx)) else {
        return voice.say(prose::LINEUP_NO_FILE.filled(prefs.prose, &[("prefix", &prefix)])).await;
    };

    if file.size > FILE_LIMIT {
        return voice.say(prose::LINEUP_TOO_BIG.filled(prefs.prose, &[("limit", &(FILE_LIMIT / MEGABYTE).to_string())])).await;
    }

    voice.working().await?;

    let bytes = file.download().await?;
    let format = wanted.format.unwrap_or_else(|| lineup::fitting(&bytes));

    if wanted.text && format == Format::Image {
        return voice.say(prose::LINEUP_NOT_TEXT.said(prefs.prose)).await;
    }

    let Some((_guard, library)) = open(ctx.data(), &prefs.language).await? else {
        return voice.say(prose::WARMING.said(prefs.prose)).await;
    };

    match blocking(ctx.data(), move || lineup::convert(&library, &bytes, format)).await? {
        Ok(made) => voice.post(posted(made, wanted.text, prefs.prose)).await.map(|_| ()),
        Err(trouble) => {
            if let Some(reason) = trouble.unexpected() {
                error!(file = file.filename, "A lineup could not be converted: {}", reason);
            }

            voice.say(trouble.told(prefs.prose)).await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Text only goes in a message when it fits one and cannot break out of its code block.
    #[test]
    fn text_is_fenced_when_it_fits() {
        assert_eq!(fenced(Format::Yaml, "Name: Holy").as_deref(), Some("```yaml\nName: Holy\n```"));
        assert_eq!(fenced(Format::WikiText, "{{Lineup\n}}").as_deref(), Some("```\n{{Lineup\n}}\n```"));
        assert_eq!(fenced(Format::Yaml, "Name: ```"), None);
        assert_eq!(fenced(Format::Yaml, &"a".repeat(MESSAGE_LIMIT)), None);
    }
}

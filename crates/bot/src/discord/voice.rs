use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use poise::CreateReply;
use poise::serenity_prelude::{self as serenity, Builder};
use tracing::{debug, warn};

use crate::people::usage::Asker;
use crate::prose::{self, Prose};

use super::{Context, Data, Error};
use super::servers::personal;

const PICK_WAIT: Duration = Duration::from_secs(5 * 60);
pub(super) type Waits = Arc<Mutex<HashMap<u64, Wait>>>;

enum Slip {
    Message(serenity::ChannelId, serenity::MessageId),
    Reply(String),
}

pub(super) struct Wait {
    due: Instant,
    slip: Slip,
    prose: Prose,
}

#[derive(Clone, Copy)]
pub(super) enum Voice<'a> {
    Command(Context<'a>),
    Press(&'a serenity::Context, &'a serenity::ComponentInteraction, &'a Data),
    Message(&'a serenity::Context, &'a serenity::Message, &'a Data),
}

#[derive(Default)]
pub(super) struct Post {
    pub(super) text: String,
    pub(super) files: Vec<(Vec<u8>, String)>,
    pub(super) rows: Vec<serenity::CreateActionRow>,
    pub(super) embed: Option<serenity::CreateEmbed>,
}

impl Post {
    pub(super) fn embed(embed: serenity::CreateEmbed) -> Self {
        Self { embed: Some(embed), ..Self::default() }
    }

    pub(super) fn text(text: impl Into<String>) -> Self {
        Self { text: text.into(), ..Self::default() }
    }

    pub(super) fn file(bytes: Vec<u8>, name: String) -> Self {
        Self::files(vec![(bytes, name)])
    }

    pub(super) fn files(files: Vec<(Vec<u8>, String)>) -> Self {
        Self { files, ..Self::default() }
    }

    pub(super) fn rows(self, rows: Vec<serenity::CreateActionRow>) -> Self {
        Self { rows, ..self }
    }

    fn reply(self, clearing: bool) -> CreateReply {
        let reply = CreateReply::default().components(self.rows).allowed_mentions(quiet());
        let reply = if clearing || !self.text.is_empty() { reply.content(self.text) } else { reply };
        let reply = self.embed.into_iter().fold(reply, CreateReply::embed);

        self.files.into_iter().fold(reply, |reply, (bytes, name)| reply.attachment(serenity::CreateAttachment::bytes(bytes, name)))
    }

    pub(super) fn edit(self) -> serenity::EditInteractionResponse {
        let attachments = self.files.into_iter().fold(serenity::EditAttachments::new(), |held, (bytes, name)| held.add(serenity::CreateAttachment::bytes(bytes, name)));

        serenity::EditInteractionResponse::new().content(self.text).embeds(self.embed.into_iter().collect()).components(self.rows).attachments(attachments)
    }

    fn message(self) -> serenity::CreateMessage {
        let message = serenity::CreateMessage::new().embeds(self.embed.into_iter().collect()).components(self.rows).allowed_mentions(quiet());
        let message = if self.text.is_empty() { message } else { message.content(self.text) };

        self.files.into_iter().fold(message, |message, (bytes, name)| message.add_file(serenity::CreateAttachment::bytes(bytes, name)))
    }

    fn revision(self) -> serenity::EditMessage {
        let attachments = self.files.into_iter().fold(serenity::EditAttachments::new(), |held, (bytes, name)| held.add(serenity::CreateAttachment::bytes(bytes, name)));

        serenity::EditMessage::new().content(self.text).embeds(self.embed.into_iter().collect()).components(self.rows).attachments(attachments).allowed_mentions(quiet())
    }
}

pub(super) enum Posted<'a> {
    Command(poise::ReplyHandle<'a>),
    Press,
    Message(serenity::MessageId),
}

impl Posted<'_> {
    async fn slip(&self, voice: Voice<'_>) -> Option<(u64, Slip)> {
        match (self, voice) {
            (Posted::Command(handle), Voice::Command(ctx)) => match handle.message().await {
                Ok(message) => Some((
                    message.id.get(),
                    match ctx {
                        poise::Context::Application(asked) => Slip::Reply(asked.interaction.token.clone()),
                        poise::Context::Prefix(_) => Slip::Message(message.channel_id, message.id),
                    },
                )),
                Err(err) => {
                    warn!("A pick list could not be found again, so it will not time out: {}", err);
                    None
                }
            },
            (Posted::Press, Voice::Press(_, press, _)) => Some((press.message.id.get(), Slip::Reply(press.token.clone()))),
            (Posted::Message(sent), Voice::Message(_, msg, _)) => Some((sent.get(), Slip::Message(msg.channel_id, *sent))),
            _ => None,
        }
    }
}

pub(super) fn waits(data: &Data) -> MutexGuard<'_, HashMap<u64, Wait>> {
    data.waits.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(super) async fn expiring(voice: Voice<'_>, posted: &Posted<'_>) {
    let Some((message, slip)) = posted.slip(voice).await else {
        return;
    };
    let wait = Wait { due: Instant::now() + PICK_WAIT, slip, prose: voice.prose() };
    let fresh = waits(voice.data()).insert(message, wait).is_none();

    if fresh {
        tokio::spawn(lapse(Arc::clone(&voice.discord().http), Arc::clone(&voice.data().waits), message));
    }
}

fn extend(held: &mut HashMap<u64, Wait>, message: Option<serenity::MessageId>, token: &str) {
    if let Some(wait) = message.and_then(|message| held.get_mut(&message.get())) {
        wait.due = Instant::now() + PICK_WAIT;
        wait.slip = Slip::Reply(token.to_owned());
    }
}

pub(super) fn touched(data: &Data, message: Option<serenity::MessageId>, token: &str) {
    extend(&mut waits(data), message, token);
}

async fn lapse(http: Arc<serenity::Http>, waits: Waits, message: u64) {
    loop {
        let due = waits.lock().unwrap_or_else(PoisonError::into_inner).get(&message).map(|wait| wait.due);
        let Some(due) = due else {
            return;
        };

        if Instant::now() < due {
            tokio::time::sleep_until(due.into()).await;
            continue;
        }

        let Some(wait) = waits.lock().unwrap_or_else(PoisonError::into_inner).remove(&message) else {
            return;
        };
        let text = prose::PICK_LAPSED.filled(wait.prose, &[("minutes", &(PICK_WAIT.as_secs() / 60).to_string())]);
        let edited = match wait.slip {
            Slip::Message(channel, sent) => channel.edit_message(&http, sent, serenity::EditMessage::new().content(text).components(Vec::new()).allowed_mentions(quiet())).await.map(drop),
            Slip::Reply(token) => serenity::EditInteractionResponse::new().content(text).components(Vec::new()).execute(&http, &token).await.map(drop),
        };

        if let Err(err) = edited {
            warn!(message, "A pick list could not be marked as timed out: {}", err);
        }

        return;
    }
}

pub(super) fn retiring(ctx: &serenity::Context, token: &str, panel: serenity::MessageId, life: Duration, text: String) {
    let (http, token) = (Arc::clone(&ctx.http), token.to_owned());

    tokio::spawn(async move {
        tokio::time::sleep(life).await;

        let closed = serenity::CreateInteractionResponseFollowup::new().content(text).components(Vec::new());

        if let Err(err) = closed.execute(&http, (Some(panel), &token)).await {
            debug!(panel = panel.get(), "A private panel was already gone when its time ran out: {}", err);
        }
    });
}

impl<'a> Voice<'a> {
    pub(super) fn data(self) -> &'a Data {
        match self {
            Voice::Command(ctx) => ctx.data(),
            Voice::Press(_, _, data) | Voice::Message(_, _, data) => data,
        }
    }

    pub(super) fn user(self) -> serenity::UserId {
        match self {
            Voice::Command(ctx) => ctx.author().id,
            Voice::Press(_, press, _) => press.user.id,
            Voice::Message(_, msg, _) => msg.author.id,
        }
    }

    pub(super) fn discord(self) -> &'a serenity::Context {
        match self {
            Voice::Command(ctx) => ctx.serenity_context(),
            Voice::Press(ctx, _, _) | Voice::Message(ctx, _, _) => ctx,
        }
    }

    pub(super) fn guild(self) -> Option<serenity::GuildId> {
        match self {
            Voice::Command(ctx) => ctx.guild_id(),
            Voice::Press(_, press, _) => press.guild_id,
            Voice::Message(_, msg, _) => msg.guild_id,
        }
    }

    pub(super) fn asker(self) -> Asker {
        self.guild().filter(|_| !self.personal()).map_or_else(|| Asker::User(self.user().get()), |guild| Asker::Server(guild.get()))
    }

    pub(super) fn personal(self) -> bool {
        match self {
            Voice::Command(poise::Context::Application(ctx)) => personal(ctx.interaction.guild_id, &ctx.interaction.authorizing_integration_owners),
            Voice::Command(ctx) => ctx.guild_id().is_none(),
            Voice::Press(_, press, _) => personal(press.guild_id, &press.authorizing_integration_owners),
            Voice::Message(_, msg, _) => msg.guild_id.is_none(),
        }
    }

    pub(super) fn prose(self) -> Prose {
        self.data().book.prose(self.user().get())
    }

    pub(super) async fn working(self) -> Result<(), Error> {
        match self {
            Voice::Command(ctx @ poise::Context::Application(_)) => ctx.defer().await?,
            Voice::Command(ctx) => {
                if let Err(err) = ctx.http().broadcast_typing(ctx.channel_id()).await {
                    warn!("The typing indicator could not be shown: {}", err);
                }
            }
            Voice::Message(ctx, msg, _) => {
                if let Err(err) = msg.channel_id.broadcast_typing(ctx).await {
                    warn!("The typing indicator could not be shown: {}", err);
                }
            }
            Voice::Press(..) => {}
        }

        Ok(())
    }

    pub(super) async fn post(self, post: Post) -> Result<Posted<'a>, Error> {
        match self {
            Voice::Command(ctx) => Ok(Posted::Command(send(ctx, post.reply(false)).await?)),
            Voice::Press(ctx, press, _) => {
                press.edit_response(ctx, post.edit()).await?;
                Ok(Posted::Press)
            }
            Voice::Message(ctx, msg, _) => {
                let message = post.message();
                let sent = match msg.channel_id.send_message(ctx, message.clone().reference_message(msg)).await {
                    Ok(sent) => sent,
                    Err(err) => {
                        warn!("An answer could not be sent as a reply, sending it on its own: {}", err);
                        msg.channel_id.send_message(ctx, message).await?
                    }
                };

                Ok(Posted::Message(sent.id))
            }
        }
    }

    pub(super) async fn amend(self, posted: &Posted<'_>, post: Post) -> Result<(), Error> {
        match (self, posted) {
            (Voice::Command(ctx), Posted::Command(handle)) => handle.edit(ctx, post.reply(true)).await?,
            (Voice::Press(ctx, press, _), _) => {
                press.edit_response(ctx, post.edit()).await?;
            }
            (Voice::Message(ctx, msg, _), Posted::Message(sent)) => {
                msg.channel_id.edit_message(ctx, *sent, post.revision()).await?;
            }
            (Voice::Command(_), _) | (Voice::Message(..), _) => {}
        }

        Ok(())
    }

    pub(super) async fn say(self, text: impl Into<String>) -> Result<(), Error> {
        self.post(Post::text(text)).await.map(|_| ())
    }
}

pub(super) fn quiet() -> serenity::CreateAllowedMentions {
    serenity::CreateAllowedMentions::new().replied_user(false)
}

pub(super) async fn send<'a>(ctx: Context<'a>, reply: CreateReply) -> Result<poise::ReplyHandle<'a>, Error> {
    let reply = reply.allowed_mentions(quiet());

    if let poise::Context::Prefix(_) = ctx {
        match ctx.send(reply.clone().reply(true)).await {
            Ok(handle) => return Ok(handle),
            Err(err) => warn!("An answer could not be sent as a reply, sending it on its own: {}", err),
        }
    }

    Ok(ctx.send(reply).await?)
}

pub(super) async fn say<'a>(ctx: Context<'a>, text: impl Into<String>) -> Result<poise::ReplyHandle<'a>, Error> {
    send(ctx, CreateReply::default().content(text)).await
}

pub(super) fn file(bytes: Vec<u8>, name: String) -> CreateReply {
    CreateReply::default().attachment(serenity::CreateAttachment::bytes(bytes, name))
}

#[cfg(test)]
mod tests {
    use super::*;

    // A pick list that is turned or jumped stays alive, one that is answered stops waiting, and nothing else is touched.
    #[test]
    fn a_pick_list_waits_from_its_last_turn() {
        let data_waits: Waits = Arc::new(Mutex::new(HashMap::new()));
        let early = Instant::now();
        let wait = |due: Instant| Wait { due, slip: Slip::Message(serenity::ChannelId::new(1), serenity::MessageId::new(5)), prose: Prose::Human };

        data_waits.lock().unwrap().insert(5, wait(early));
        extend(&mut data_waits.lock().unwrap(), Some(serenity::MessageId::new(5)), "token");
        extend(&mut data_waits.lock().unwrap(), Some(serenity::MessageId::new(6)), "other");
        extend(&mut data_waits.lock().unwrap(), None, "none");

        let held = data_waits.lock().unwrap();

        assert_eq!(held.len(), 1);
        assert!(held[&5].due >= early + PICK_WAIT);
        assert!(matches!(&held[&5].slip, Slip::Reply(token) if token == "token"));
        assert_eq!(prose::PICK_LAPSED.filled(Prose::Human, &[("minutes", &(PICK_WAIT.as_secs() / 60).to_string())]), "Nothing was picked for 5 minutes, so I've dropped that request");
    }
}

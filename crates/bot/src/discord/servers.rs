use poise::serenity_prelude as serenity;
use tracing::{error, info, warn};

use crate::people::whitelist::{self, Listed};
use crate::prose::{self, Line, Prose};

use super::{Data, Error};
use super::presses::{on_modal, on_press};

const NOTICE_TRIES: usize = 5;

pub(super) fn refusal(guild: Option<serenity::GuildId>, personal: bool) -> Option<&'static Line> {
    let line = if whitelist::settled() { &prose::UNLISTED } else { &prose::WHITELIST_DOWN };

    guild.filter(|guild| !personal && !whitelist::admits(guild.get())).map(|_| line)
}

pub(super) fn encodes_for(personal: bool, user: serenity::UserId) -> bool {
    !personal || whitelist::trusts(user.get())
}

pub(super) fn personal(guild: Option<serenity::GuildId>, owners: &serenity::AuthorizingIntegrationOwners) -> bool {
    guild.is_none() || !owners.0.iter().any(|owner| matches!(owner, serenity::AuthorizingIntegrationOwner::GuildInstall(_)))
}

pub(super) async fn on_event(ctx: &serenity::Context, event: &serenity::FullEvent, data: &Data) -> Result<(), Error> {
    match event {
        serenity::FullEvent::GuildCreate { guild, .. } if !whitelist::admits(guild.id.get()) && !whitelist::settled() => {
            error!(guild = guild.id.get(), name = guild.name, "Staying in a server that is not on the whitelist, because the whitelist could not be read");
        }
        serenity::FullEvent::GuildCreate { guild, .. } if !whitelist::admits(guild.id.get()) => {
            warn!(guild = guild.id.get(), name = guild.name, "Leaving a server that is not on the whitelist");
            leave(ctx, guild.id, notice_spots(guild)).await;
        }
        serenity::FullEvent::GuildCreate { guild, .. } => whitelist::rename(Listed::Server, guild.id.get(), &guild.name),
        serenity::FullEvent::ChannelDelete { channel, .. } => {
            if data.board.forget(channel.id.get()) {
                info!(channel = channel.id.get(), server = channel.guild_id.get(), "A notice channel was deleted, forgetting it");
            }
        }
        serenity::FullEvent::GuildDelete { incomplete, .. } if !incomplete.unavailable => {
            let dropped = data.board.leave(incomplete.id.get());

            if dropped > 0 {
                info!(server = incomplete.id.get(), channels = dropped, "Left a server that had notices, forgetting its channels");
            }
        }
        serenity::FullEvent::InteractionCreate { interaction: serenity::Interaction::Component(press) } => on_press(ctx, press, data).await?,
        serenity::FullEvent::InteractionCreate { interaction: serenity::Interaction::Modal(form) } => on_modal(ctx, form, data).await?,
        _ => {}
    }

    Ok(())
}

fn notice_spots(guild: &serenity::Guild) -> Vec<serenity::ChannelId> {
    let mut text: Vec<&serenity::GuildChannel> = guild.channels.values().filter(|channel| channel.kind == serenity::ChannelType::Text).collect();

    text.sort_by_key(|channel| (channel.position, channel.id));

    let mut spots: Vec<serenity::ChannelId> = Vec::new();

    for channel in guild.system_channel_id.into_iter().chain(text.iter().map(|channel| channel.id)) {
        if spots.len() >= NOTICE_TRIES {
            break;
        }

        if !spots.contains(&channel) {
            spots.push(channel);
        }
    }

    spots
}

async fn leave(ctx: &serenity::Context, guild: serenity::GuildId, spots: Vec<serenity::ChannelId>) {
    let mut told = false;

    for channel in spots {
        if channel.say(ctx, prose::UNLISTED.said(Prose::Human)).await.is_ok() {
            told = true;
            break;
        }
    }

    if !told {
        warn!(guild = guild.get(), "No channel would take the whitelist notice");
    }

    if let Err(err) = guild.leave(ctx).await {
        error!(guild = guild.get(), "Could not leave a server that is not on the whitelist: {}", err);
    }
}

pub(super) async fn turn_away(ctx: &serenity::Context, guild: serenity::GuildId) -> bool {
    let Some(spots) = ctx.cache.guild(guild).map(|held| notice_spots(&held)) else {
        return false;
    };

    leave(ctx, guild, spots).await;
    true
}

#[cfg(test)]
mod tests {
    use crate::discord::encodes::may_stop;

    use super::*;

    const ME: serenity::UserId = serenity::UserId::new(42);

    // DMs and a person's own install are open to everyone, but only listed users get something new encoded there.
    #[test]
    fn personal_use_answers_but_only_encodes_for_listed_users() {
        let owner = serenity::UserId::new(1360862647578394704);
        let elsewhere = Some(serenity::GuildId::new(7));
        let by_server = serenity::AuthorizingIntegrationOwners(vec![serenity::AuthorizingIntegrationOwner::GuildInstall(elsewhere), serenity::AuthorizingIntegrationOwner::UserInstall(ME)]);
        let by_user = serenity::AuthorizingIntegrationOwners(vec![serenity::AuthorizingIntegrationOwner::UserInstall(ME)]);

        assert!(personal(None, &by_server), "a DM is personal however she was installed");
        assert!(personal(elsewhere, &by_user), "her own install in someone else's server is personal");
        assert!(!personal(elsewhere, &by_server), "a server that installed her is not");
        assert_eq!(refusal(None, true), None);
        assert!(refusal(elsewhere, false).is_some(), "a server that isn't listed is turned away");
        assert_eq!(refusal(elsewhere, true), None, "the whitelist is for servers that install her");
        assert!(encodes_for(false, ME));
        assert!(encodes_for(true, owner));
        assert!(!encodes_for(true, ME));
        assert!(may_stop(7, 7), "whoever asked can terminate their own encode");
        assert!(may_stop(7, owner.get()), "and so can an admin, whoever asked");
        assert!(!may_stop(7, 8));
    }
}

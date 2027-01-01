use std::cmp::Reverse;

use poise::serenity_prelude as serenity;
use tracing::warn;

use crate::feed::board::{self, Ask, Board, Target, Topic, Wanted};
use crate::prose::{self, Line, Prose};
use crate::request::fuzzy::Query;

use super::Error;
use super::lists::{Choice, OPTION_LIMIT, offer_choices};
use super::prefix::prefix_of;
use super::voice::Voice;

pub(super) const SET: &str = "ns";
pub(super) const REMOVE: &str = "nr";
const REPLY_ROOM: usize = 1800;
const NOTHING_YET: &str = "No notices yet";
const MANAGER: serenity::Permissions = serenity::Permissions::VIEW_CHANNEL.union(serenity::Permissions::MANAGE_WEBHOOKS);
const POSTER: serenity::Permissions = serenity::Permissions::VIEW_CHANNEL.union(serenity::Permissions::SEND_MESSAGES).union(serenity::Permissions::EMBED_LINKS);

struct Spot {
    id: u64,
    name: String,
    order: (u16, u16, u64),
    mine: serenity::Permissions,
    theirs: serenity::Permissions,
}

impl Spot {
    fn open(&self) -> bool {
        self.theirs.contains(MANAGER)
    }

    fn seen(&self) -> bool {
        self.mine.contains(serenity::Permissions::VIEW_CHANNEL)
    }
}

async fn spots(voice: Voice<'_>, guild: serenity::GuildId) -> Result<Vec<Spot>, Error> {
    let ctx = voice.discord();
    let me = ctx.cache.current_user().id;
    let pressed = match voice {
        Voice::Press(_, press, _) => press.member.as_ref(),
        _ => None,
    };
    let fetched = match pressed {
        Some(_) => None,
        None => Some(guild.member(ctx, voice.user()).await?),
    };
    let own = guild.member(ctx, me).await?;
    let asker = pressed.or(fetched.as_ref()).ok_or("the member who asked is unknown")?;
    let held = ctx.cache.guild(guild).ok_or("the server is not in the cache")?;
    let shelf = |channel: &serenity::GuildChannel| channel.parent_id.and_then(|parent| held.channels.get(&parent)).map_or(0, |category| category.position.saturating_add(1));
    let mut spots: Vec<Spot> = held
        .channels
        .values()
        .filter(|channel| matches!(channel.kind, serenity::ChannelType::Text | serenity::ChannelType::News))
        .map(|channel| Spot {
            id: channel.id.get(),
            name: channel.name.clone(),
            order: (shelf(channel), channel.position, channel.id.get()),
            mine: held.user_permissions_in(channel, &own),
            theirs: held.user_permissions_in(channel, asker),
        })
        .collect();

    spots.sort_by_key(|spot| spot.order);

    Ok(spots)
}

fn tidy(board: &Board, server: u64, spots: &[Spot]) -> Vec<(u64, Wanted)> {
    let mut held = board.of(server);

    held.retain(|(channel, _)| {
        let known = spots.iter().any(|spot| spot.id == *channel);

        if !known {
            warn!(channel, server, "A notice channel no longer exists, forgetting it");
            board.forget(*channel);
        }

        known
    });

    held
}

fn brief(lines: &[String]) -> String {
    let mut text = String::new();
    let mut left = lines.len();

    for line in lines {
        if text.len() + line.len() > REPLY_ROOM {
            break;
        }

        if !text.is_empty() {
            text.push('\n');
        }

        text.push_str(line);
        left -= 1;
    }

    if left > 0 {
        text.push_str(&format!("\n…and {left} more"));
    }

    text
}

fn settle(board: &Board, server: u64, spots: &[Spot], channel: u64, topic: Topic, setting: bool, prose: Prose) -> String {
    let line = match spots.iter().find(|spot| spot.id == channel) {
        None => &prose::NOTICE_UNSEEN,
        Some(spot) if !spot.open() => &prose::NOTICE_FORBIDDEN,
        Some(spot) if setting && !spot.mine.contains(POSTER) => &prose::NOTICE_MUTED,
        Some(_) if setting && board.add(channel, server, topic) => &prose::NOTICE_SET,
        Some(_) if setting => &prose::NOTICE_HAD,
        Some(_) if board.remove(channel, topic) => &prose::NOTICE_GONE,
        Some(_) => &prose::NOTICE_LACKED,
    };

    let linked = format!("<#{channel}>");

    line.filled(prose, &[("channel", linked.as_str()), ("what", topic.what())])
}

fn matching<'a>(spots: Vec<&'a Spot>, name: &str) -> Vec<&'a Spot> {
    let query = Query::new(name);
    let mut scored: Vec<(u32, &Spot)> = spots.into_iter().filter_map(|spot| query.score(&spot.name).map(|score| (score, spot))).collect();

    scored.sort_by_key(|(score, spot)| (Reverse(*score), spot.order));
    scored.into_iter().map(|(_, spot)| spot).collect()
}

async fn choose(voice: Voice<'_>, line: &Line, topic: Topic, tag: &str, spots: Vec<&Spot>, held: &[(u64, Wanted)], missing: String) -> Result<(), Error> {
    if spots.is_empty() {
        return voice.say(missing).await;
    }

    let choices: Vec<Choice> = spots
        .into_iter()
        .map(|spot| {
            let getting = held.iter().find(|(channel, _)| *channel == spot.id).map_or_else(|| NOTHING_YET.to_owned(), |(_, wanted)| wanted.summary());

            (format!("#{}", spot.name).chars().take(OPTION_LIMIT).collect(), format!("{tag}|{}|{}", spot.id, topic.slug()), getting)
        })
        .collect();

    offer_choices(voice, line.filled(voice.prose(), &[("what", topic.what())]), choices).await
}

pub(super) async fn serve(voice: Voice<'_>, text: &str) -> Result<(), Error> {
    let prose = voice.prose();
    let ask = match board::ask(text) {
        Ok(ask) => ask,
        Err(reason) => return voice.say(prose::SEE_HELP.filled(prose, &[("reason", &reason), ("prefix", &prefix_of(voice.data(), voice.user().get()))])).await,
    };
    let Some(guild) = voice.guild().filter(|_| !voice.personal()) else {
        return voice.say(prose::NOTICE_SERVER.said(prose)).await;
    };

    voice.working().await?;

    let server = guild.get();
    let spots = spots(voice, guild).await?;
    let board = &voice.data().board;
    let held = tidy(board, server, &spots);
    let nameless = |name: &str| prose::NO_CHANNEL.filled(prose, &[("name", name)]);

    match ask {
        Ask::Show => {
            let lines: Vec<String> = spots.iter().filter_map(|spot| held.iter().find(|(channel, _)| *channel == spot.id)).map(|(channel, wanted)| format!("<#{channel}> • {}", wanted.summary())).collect();

            if lines.is_empty() {
                return voice.say(prose::NOTICES_NONE.filled(prose, &[("prefix", &prefix_of(voice.data(), voice.user().get()))])).await;
            }

            voice.say(format!("{}\n{}", prose::NOTICES_HERE.said(prose), brief(&lines))).await
        }
        Ask::Set(topic, target) => {
            let open: Vec<&Spot> = spots.iter().filter(|spot| spot.seen() && spot.open()).collect();

            match target {
                Target::Channels(channels) => {
                    let lines: Vec<String> = channels.into_iter().map(|channel| settle(board, server, &spots, channel, topic, true, prose)).collect();

                    voice.say(brief(&lines)).await
                }
                Target::Query(name) => choose(voice, &prose::NOTICE_WHERE, topic, SET, matching(open, &name), &held, nameless(&name)).await,
                Target::Pick | Target::Every => choose(voice, &prose::NOTICE_WHERE, topic, SET, open, &held, prose::NOTICE_DENIED.said(prose).to_owned()).await,
            }
        }
        Ask::Remove(topic, target) => {
            let carrying: Vec<&Spot> = spots.iter().filter(|spot| held.iter().any(|(channel, wanted)| *channel == spot.id && wanted.carries(topic))).collect();
            let nowhere = if carrying.is_empty() { &prose::NOTICE_NOWHERE } else { &prose::NOTICE_DENIED }.filled(prose, &[("what", topic.what())]);
            let open: Vec<&Spot> = carrying.into_iter().filter(|spot| spot.open()).collect();

            match target {
                Target::Channels(channels) => {
                    let lines: Vec<String> = channels.into_iter().map(|channel| settle(board, server, &spots, channel, topic, false, prose)).collect();

                    voice.say(brief(&lines)).await
                }
                Target::Every if open.is_empty() => voice.say(nowhere).await,
                Target::Every => {
                    let lines: Vec<String> = open.into_iter().map(|spot| settle(board, server, &spots, spot.id, topic, false, prose)).collect();

                    voice.say(brief(&lines)).await
                }
                Target::Query(name) if !open.is_empty() => choose(voice, &prose::NOTICE_WHICH, topic, REMOVE, matching(open, &name), &held, nameless(&name)).await,
                Target::Query(_) | Target::Pick => choose(voice, &prose::NOTICE_WHICH, topic, REMOVE, open, &held, nowhere).await,
            }
        }
    }
}

pub(super) async fn picked(voice: Voice<'_>, setting: bool, channel: &str, slug: &str) -> Result<(), Error> {
    let (Some(guild), Ok(channel), Some(topic)) = (voice.guild(), channel.parse::<u64>(), Topic::read(slug)) else {
        return Ok(());
    };
    let spots = spots(voice, guild).await?;

    voice.say(settle(&voice.data().board, guild.get(), &spots, channel, topic, setting, voice.prose())).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spot(id: u64, name: &str, mine: serenity::Permissions, theirs: serenity::Permissions) -> Spot {
        Spot { id, name: name.to_owned(), order: (0, 0, id), mine, theirs }
    }

    // Who may change a channel's notices, and where she can actually post, decide every answer.
    #[test]
    fn a_channel_is_settled_by_both_sets_of_permissions() {
        let board = Board::default();
        let spots = [spot(1, "updates", POSTER, MANAGER), spot(2, "staff", POSTER, serenity::Permissions::VIEW_CHANNEL), spot(3, "read-only", serenity::Permissions::VIEW_CHANNEL, MANAGER)];
        let said = |channel: u64, setting: bool| settle(&board, 9, &spots, channel, Topic::Status, setting, Prose::Human);

        assert_eq!(said(7, true), "<#7> isn't a text channel in this server");
        assert_eq!(said(2, true), "You need Manage Webhooks in <#2> to change its notices");
        assert_eq!(said(3, true), "I can't post in <#3>. I need View Channel, Send Messages, and Embed Links there");
        assert!(board.of(9).is_empty(), "nothing above was allowed to change anything");
        assert_eq!(matching(spots.iter().collect(), "read").iter().map(|spot| spot.id).collect::<Vec<u64>>(), [3]);
        assert_eq!(brief(&["a".repeat(1000), "b".repeat(1000), "c".to_owned()]), format!("{}\n…and 2 more", "a".repeat(1000)));
    }
}

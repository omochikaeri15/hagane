use poise::{CreateReply, serenity_prelude as serenity};
use tracing::debug;

use crate::people::prefs::ENGLISH;
use crate::prose::{self, greeting};
use crate::request::grammar::Kind;

use super::{Context, Data, Error, open, prose_of};
use super::admin::manage;
use super::feed::serve;
use super::help::explain;
use super::lineups::transmuted;
use super::popular::rank;
use super::prefix::unasked;
use super::search::{Scope, asked};
use super::settings::{OPEN_SETTINGS, change, settings_view};
use super::updates::serve_update;
use super::voice::{Voice, file, say, send};

const LICENSES: &str = concat!(
    "========================================================================\nHAGANE\n========================================================================\n",
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../LICENSE")),
    "\n",
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../foundry/assets/licenses.txt")),
);

const LEGAL: &str = "Not affiliated with PONOS Corp.";
const INVITE_LINK: &str = "https://discord.com/oauth2/authorize?client_id=1573934721933508639";

#[poise::command(slash_command, prefix_command, install_context = "Guild|User", interaction_context = "Guild|BotDm|PrivateChannel", aliases("web", "w"))]
pub(super) async fn website(ctx: Context<'_>) -> Result<(), Error> {
    say(ctx, prose::WEBSITE.said(prose_of(ctx))).await?;
    Ok(())
}

#[poise::command(prefix_command, aliases("wl"))]
pub(super) async fn whitelist(ctx: Context<'_>, #[rest] request: Option<String>) -> Result<(), Error> {
    manage(ctx, request.as_deref().unwrap_or_default()).await
}

#[poise::command(prefix_command, aliases("u"))]
pub(super) async fn update(ctx: Context<'_>, #[rest] request: Option<String>) -> Result<(), Error> {
    serve_update(ctx, request.as_deref().unwrap_or_default()).await
}

#[poise::command(prefix_command)]
pub(super) async fn donothing(ctx: Context<'_>) -> Result<(), Error> {
    say(ctx, prose::DO_NOTHING.said(prose_of(ctx))).await?;
    Ok(())
}

async fn greet(ctx: Context<'_>, more: Option<&str>, lines: &greeting::Lines) -> Result<(), Error> {
    if more.is_some() && unasked(ctx.prefix()) {
        debug!("Chat that only opened with a greeting was left alone");
        return Ok(());
    }

    let line = lines.said(prose_of(ctx));
    let line = if line.contains(greeting::ENEMIES) { line.replace(greeting::ENEMIES, &counting(ctx.data()).await?) } else { line.to_owned() };

    say(ctx, line).await?;
    Ok(())
}

async fn counting(data: &Data) -> Result<String, Error> {
    let library = open(data, ENGLISH).await?;

    Ok(library.and_then(|(_guard, library)| greeting::herd(library.enemies.iter().map(|enemy| enemy.name.as_str()))).unwrap_or_else(|| greeting::USUAL.to_owned()))
}

#[poise::command(slash_command, prefix_command, install_context = "Guild|User", interaction_context = "Guild|BotDm|PrivateChannel", aliases("inv", "i"))]
pub(super) async fn invite(ctx: Context<'_>) -> Result<(), Error> {
    say(ctx, prose::INVITE.filled(prose_of(ctx), &[("link", INVITE_LINK)])).await?;
    Ok(())
}

#[poise::command(slash_command, prefix_command, install_context = "Guild|User", interaction_context = "Guild|BotDm|PrivateChannel", aliases("license", "l"))]
pub(super) async fn legal(ctx: Context<'_>) -> Result<(), Error> {
    send(ctx, file(LICENSES.as_bytes().to_vec(), "licenses.txt".to_owned()).content(LEGAL)).await?;
    Ok(())
}

#[poise::command(slash_command, prefix_command, install_context = "Guild|User", interaction_context = "Guild|BotDm|PrivateChannel", aliases("set"))]
pub(super) async fn settings(ctx: Context<'_>, #[description = "A setting and what to set it to, like format webp or prefix 🐱"] #[rest] request: Option<String>) -> Result<(), Error> {
    if let Some(asked) = request.as_deref().map(str::trim).filter(|asked| !asked.is_empty()) {
        return change(ctx, asked).await;
    }

    if let poise::Context::Prefix(_) = ctx {
        let open = serenity::CreateButton::new(OPEN_SETTINGS).label("Open Settings").style(serenity::ButtonStyle::Primary);

        send(ctx, CreateReply::default().content(prose::SETTINGS_PROMPT.said(prose_of(ctx))).components(vec![serenity::CreateActionRow::Buttons(vec![open])])).await?;
        return Ok(());
    }

    let owner = ctx.author().id.get();
    let (embed, rows) = settings_view(owner, &ctx.data().book.get(owner), 0);

    send(ctx, CreateReply::default().embed(embed).components(rows).ephemeral(true)).await?;
    Ok(())
}

#[poise::command(slash_command, prefix_command, install_context = "Guild|User", interaction_context = "Guild|BotDm|PrivateChannel", aliases("c"))]
pub(super) async fn cat(ctx: Context<'_>, #[description = "ID-form or name, then stats or anim"] #[rest] request: Option<String>) -> Result<(), Error> {
    asked(Voice::Command(ctx), Scope::Only(Kind::Cat), request.as_deref().unwrap_or_default()).await
}

#[poise::command(slash_command, prefix_command, install_context = "Guild|User", interaction_context = "Guild|BotDm|PrivateChannel", aliases("e"))]
pub(super) async fn enemy(ctx: Context<'_>, #[description = "ID or name, then stats or anim"] #[rest] request: Option<String>) -> Result<(), Error> {
    asked(Voice::Command(ctx), Scope::Only(Kind::Enemy), request.as_deref().unwrap_or_default()).await
}

#[poise::command(slash_command, prefix_command, install_context = "Guild|User", interaction_context = "Guild|BotDm|PrivateChannel", aliases("s"))]
pub(super) async fn stage(ctx: Context<'_>, #[description = "A stage's name or ID like R 1 2, then --crowns 1 to 4, or --plate and text to draw a nameplate"] #[rest] request: Option<String>) -> Result<(), Error> {
    asked(Voice::Command(ctx), Scope::Only(Kind::Stage), request.as_deref().unwrap_or_default()).await
}

#[poise::command(slash_command, prefix_command, install_context = "Guild|User", interaction_context = "Guild|BotDm|PrivateChannel", aliases("m"))]
pub(super) async fn map(ctx: Context<'_>, #[description = "A map's name or ID like R 100, then --crowns 1 to 4, or --plate and text to draw a nameplate"] #[rest] request: Option<String>) -> Result<(), Error> {
    asked(Voice::Command(ctx), Scope::Only(Kind::Map), request.as_deref().unwrap_or_default()).await
}

#[poise::command(slash_command, prefix_command, install_context = "Guild|User", interaction_context = "Guild|BotDm|PrivateChannel", aliases("bg", "b"))]
pub(super) async fn background(ctx: Context<'_>, #[description = "ID or stage name, then --seed, --range, --offset, --dimensions, or --format"] #[rest] request: Option<String>) -> Result<(), Error> {
    asked(Voice::Command(ctx), Scope::Backdrop, request.as_deref().unwrap_or_default()).await
}

#[poise::command(slash_command, prefix_command, install_context = "Guild|User", interaction_context = "Guild|BotDm|PrivateChannel", aliases("a"))]
pub(super) async fn audio(ctx: Context<'_>, #[description = "A track's ID like 5 or its name, or a stage's name, then --boss"] #[rest] id: Option<String>) -> Result<(), Error> {
    asked(Voice::Command(ctx), Scope::Theme, id.as_deref().unwrap_or_default()).await
}

#[poise::command(slash_command, prefix_command, install_context = "Guild|User", interaction_context = "Guild|BotDm|PrivateChannel", aliases("t"))]
pub(super) async fn transmute(ctx: Context<'_>, #[description = "A lineup's PNG, YAML, or WikiText file"] file: Option<serenity::Attachment>, #[description = "png, yaml, or wikitext, then --text to get it as a message"] #[rest] request: Option<String>) -> Result<(), Error> {
    transmuted(ctx, file.as_ref(), request.as_deref().unwrap_or_default()).await
}

#[poise::command(slash_command, prefix_command, install_context = "Guild|User", interaction_context = "Guild|BotDm|PrivateChannel", aliases("p"))]
pub(super) async fn popular(ctx: Context<'_>, #[description = "A name for its rank, or cat, enemy, stage, or audio for a list"] #[rest] request: Option<String>) -> Result<(), Error> {
    rank(ctx, request.as_deref()).await
}

#[poise::command(slash_command, prefix_command, install_context = "Guild|User", interaction_context = "Guild|BotDm|PrivateChannel", aliases("f"))]
pub(super) async fn feed(ctx: Context<'_>, #[description = "set or remove, then website, bot, status, leaks, all, en, jp, kr, or tw, then a channel"] #[rest] request: Option<String>) -> Result<(), Error> {
    serve(Voice::Command(ctx), request.as_deref().unwrap_or_default()).await
}

#[poise::command(slash_command, prefix_command, install_context = "Guild|User", interaction_context = "Guild|BotDm|PrivateChannel", aliases("h"))]
pub(super) async fn help(ctx: Context<'_>, #[description = "A command to explain, like cat or enemy"] #[rest] command: Option<String>) -> Result<(), Error> {
    explain(ctx, command.as_deref()).await
}

#[poise::command(prefix_command, aliases("hello"))]
pub(super) async fn hi(ctx: Context<'_>, #[rest] more: Option<String>) -> Result<(), Error> {
    greet(ctx, more.as_deref(), &greeting::HELLO).await
}

#[poise::command(prefix_command)]
pub(super) async fn bye(ctx: Context<'_>, #[rest] more: Option<String>) -> Result<(), Error> {
    greet(ctx, more.as_deref(), &greeting::BYE).await
}

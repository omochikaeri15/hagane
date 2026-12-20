use super::{Context, Error, Kind, Scope, Voice, asked, explain, greet, rank};

#[poise::command(slash_command, prefix_command, install_context = "Guild|User", interaction_context = "Guild|BotDm|PrivateChannel", aliases("c"))]
pub(super) async fn cat(ctx: Context<'_>, #[description = "ID-form or name, then stats or anim"] #[rest] request: Option<String>) -> Result<(), Error> {
    asked(Voice::Command(ctx), Scope::Only(Kind::Cat), request.as_deref().unwrap_or_default()).await
}

#[poise::command(slash_command, prefix_command, install_context = "Guild|User", interaction_context = "Guild|BotDm|PrivateChannel", aliases("e"))]
pub(super) async fn enemy(ctx: Context<'_>, #[description = "ID or name, then stats or anim"] #[rest] request: Option<String>) -> Result<(), Error> {
    asked(Voice::Command(ctx), Scope::Only(Kind::Enemy), request.as_deref().unwrap_or_default()).await
}

#[poise::command(slash_command, prefix_command, install_context = "Guild|User", interaction_context = "Guild|BotDm|PrivateChannel", aliases("s"))]
pub(super) async fn stage(ctx: Context<'_>, #[description = "A stage's name or ID like R 1 2, then --crowns 1 to 4"] #[rest] request: Option<String>) -> Result<(), Error> {
    asked(Voice::Command(ctx), Scope::Only(Kind::Stage), request.as_deref().unwrap_or_default()).await
}

#[poise::command(slash_command, prefix_command, install_context = "Guild|User", interaction_context = "Guild|BotDm|PrivateChannel", aliases("m"))]
pub(super) async fn map(ctx: Context<'_>, #[description = "A map's name or ID like R 100, then --crowns 1 to 4"] #[rest] request: Option<String>) -> Result<(), Error> {
    asked(Voice::Command(ctx), Scope::Only(Kind::Map), request.as_deref().unwrap_or_default()).await
}

#[poise::command(slash_command, prefix_command, install_context = "Guild|User", interaction_context = "Guild|BotDm|PrivateChannel", aliases("bg", "b"))]
pub(super) async fn background(ctx: Context<'_>, #[description = "ID or stage name, then --seed, --range, --offset, --dimensions or --format"] #[rest] request: Option<String>) -> Result<(), Error> {
    asked(Voice::Command(ctx), Scope::Backdrop, request.as_deref().unwrap_or_default()).await
}

#[poise::command(slash_command, prefix_command, install_context = "Guild|User", interaction_context = "Guild|BotDm|PrivateChannel", aliases("a"))]
pub(super) async fn audio(ctx: Context<'_>, #[description = "A track's ID like 5, or a stage's name, then --boss"] #[rest] id: Option<String>) -> Result<(), Error> {
    asked(Voice::Command(ctx), Scope::Theme, id.as_deref().unwrap_or_default()).await
}

#[poise::command(slash_command, prefix_command, install_context = "Guild|User", interaction_context = "Guild|BotDm|PrivateChannel", aliases("p"))]
pub(super) async fn popular(ctx: Context<'_>) -> Result<(), Error> {
    rank(ctx).await
}

#[poise::command(slash_command, prefix_command, install_context = "Guild|User", interaction_context = "Guild|BotDm|PrivateChannel", aliases("h"))]
pub(super) async fn help(ctx: Context<'_>, #[description = "A command to explain, like cat or enemy"] #[rest] command: Option<String>) -> Result<(), Error> {
    explain(ctx, command.as_deref()).await
}

#[poise::command(prefix_command)]
pub(super) async fn hi(ctx: Context<'_>, #[rest] more: Option<String>) -> Result<(), Error> {
    greet(ctx, more.as_deref()).await
}

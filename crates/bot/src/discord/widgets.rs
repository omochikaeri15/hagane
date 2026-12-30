use poise::serenity_prelude as serenity;

const EMBED_COLOR: u32 = 0x2468A8;
pub(super) const JUMP: &str = "jump";
const CUSTOMIZE: &str = "Press to Customize This Card";
pub(super) const PAGE_DIGITS: u16 = 2;

pub(super) fn turns(shown: usize, pages: usize, turn: impl Fn(String) -> String) -> Vec<serenity::CreateButton> {
    let button = |to: Option<usize>, side: &str, label: &str| serenity::CreateButton::new(turn(to.map_or_else(|| side.to_owned(), |to| to.to_string()))).label(label).style(serenity::ButtonStyle::Secondary).disabled(to.is_none());

    vec![
        button(shown.checked_sub(1), "first", "◀"),
        serenity::CreateButton::new(turn(format!("{JUMP}{shown}"))).label(format!("{} / {pages}", shown + 1)).style(serenity::ButtonStyle::Secondary).disabled(pages <= 1),
        button(Some(shown + 1).filter(|next| *next < pages), "last", "▶"),
    ]
}

pub(super) fn pager(shown: usize, pages: usize, turn: impl Fn(String) -> String) -> serenity::CreateActionRow {
    serenity::CreateActionRow::Buttons(turns(shown, pages, turn))
}

pub(super) fn page_box(id: String, shown: usize, pages: usize) -> serenity::CreateInteractionResponse {
    let input = serenity::CreateInputText::new(serenity::InputTextStyle::Short, format!("Page (1 to {pages})"), "page").placeholder((shown + 1).to_string()).max_length(PAGE_DIGITS).required(false);

    serenity::CreateInteractionResponse::Modal(serenity::CreateModal::new(id, "Go to page").components(vec![serenity::CreateActionRow::InputText(input)]))
}

pub(super) fn lit(on: bool) -> serenity::ButtonStyle {
    if on { serenity::ButtonStyle::Success } else { serenity::ButtonStyle::Secondary }
}

pub(super) fn untitled(description: &str) -> serenity::CreateEmbed {
    serenity::CreateEmbed::new().description(description).color(EMBED_COLOR)
}

pub(super) fn page(title: &str, description: &str) -> serenity::CreateEmbed {
    serenity::CreateEmbed::new().title(title).description(description).color(EMBED_COLOR)
}

pub(super) fn caption(custom: String, label: &str) -> serenity::CreateButton {
    serenity::CreateButton::new(custom).label(label).style(serenity::ButtonStyle::Secondary).disabled(true)
}

pub(super) fn folded(custom: String) -> Vec<serenity::CreateActionRow> {
    vec![serenity::CreateActionRow::Buttons(vec![serenity::CreateButton::new(custom).label(CUSTOMIZE).style(serenity::ButtonStyle::Primary)])]
}

pub(super) fn pick(current: bool, custom: String, label: &str) -> serenity::CreateButton {
    serenity::CreateButton::new(custom).label(label).style(if current { serenity::ButtonStyle::Success } else { serenity::ButtonStyle::Secondary })
}

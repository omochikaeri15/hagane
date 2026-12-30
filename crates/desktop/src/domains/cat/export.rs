use std::collections::HashMap;

use codex::cat::unit::Equipment;
use codex::combat::{Foe, Worn};
use foundry::systems::combat::lens::Lens;
use foundry::common::context::GlobalContext;
use foundry::domains::cat::grants::Grants;
use foundry::domains::cat::scanner::CatEntry;
use foundry::domains::cat::statblock::{self, Subject};
use foundry::domains::settings::Settings;
use foundry::systems::loadout::{self, Export};

use crate::common::SpriteSheet;
use crate::widget::statblock_export::{Output, Request, Written};

use super::DetailTab;

pub(super) struct Ctx<'a> {
    pub(super) tab: DetailTab,
    pub(super) cat: &'a CatEntry,
    pub(super) form: usize,
    pub(super) current_level: i32,
    pub(super) level_input: &'a str,
    pub(super) talent_levels: Option<&'a HashMap<u8, u8>>,
    pub(super) is_conjure_expanded: bool,
    pub(super) sheets: &'a [SpriteSheet],
    pub(super) coins: &'a [SpriteSheet],
    pub(super) global: GlobalContext<'a>,
    pub(super) settings: &'a Settings,
    pub(super) grants: Option<&'a Grants>,
    pub(super) foe: Foe,
    pub(super) lens: Lens,
    pub(super) orbs: Vec<Worn>,
}

fn subject<'a>(ctx: &'a Ctx<'a>) -> Subject<'a> {
    Subject {
        cat: ctx.cat,
        form: ctx.form,
        current_level: ctx.current_level,
        level_input: ctx.level_input,
        talent_levels: ctx.talent_levels,
        is_conjure_expanded: ctx.is_conjure_expanded,
        global: ctx.global,
        grants: ctx.grants,
        lens: ctx.lens,
        orbs: &ctx.orbs,
    }
}

pub(super) fn output(ctx: Ctx<'_>, catalog: &[Equipment], export: Export) -> Option<Output> {
    if ctx.tab != DetailTab::Abilities {
        return request(ctx).map(Output::Image);
    }

    if export == Export::Graph {
        return Some(Output::Image(Request::graph(statblock::graph(subject(&ctx), |_| ctx.foe)?, ctx.sheets, ctx.settings)));
    }

    let Some(format) = export.text() else {
        return request(ctx).map(Output::Image);
    };
    let spoken = ctx.global.vault.vds.names.book(&ctx.global.vault.vfs, ctx.global.localizable);
    let unit = statblock::loadout(&subject(&ctx), catalog, format, &spoken);

    Some(Output::Text(Written { body: loadout::text(&unit, format)?, file: loadout::file_name(&unit, format)? }))
}

fn request(ctx: Ctx<'_>) -> Option<Request> {
    let subject = subject(&ctx);

    match ctx.tab {
        DetailTab::Abilities => Some(Request::statblock(statblock::build_against(subject, |_| ctx.foe)?, ctx.sheets, ctx.settings)),
        DetailTab::Talents => Some(Request::talents(statblock::talents(subject)?, ctx.sheets, ctx.coins, ctx.settings)),
        DetailTab::Details => Some(Request::details(statblock::details(ctx.cat, ctx.form, ctx.global), ctx.settings)),
        DetailTab::Animation => None,
    }
}
